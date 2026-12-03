//! The guarded HTTPS client: one request at a time to a vetted URL, on an address that was
//! checked, never following a redirect, with the answer's size and the whole call's time capped.

use crate::address::permitted;
use crate::cidr::Cidr;
use crate::dns::Resolver;
use crate::target::Target;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::header::{CONNECTION, HOST, LOCATION};
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
use rustls::{ClientConfig, RootCertStore};
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use url::Host;

const DEFAULT_MAX_BODY: usize = 256 * 1024;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
const PORT: u16 = 443;

/// Why a call gave no answer. It never carries the URL, which may hold a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EgressError {
    /// The URL is not https on port 443 without credentials, or names a forbidden address.
    Url(&'static str),
    /// The name did not resolve.
    Resolve,
    /// The name resolves to an address no call may reach.
    Address,
    /// No resolved address accepted a connection.
    Connect,
    /// The TLS handshake failed.
    Tls,
    /// The HTTP exchange failed.
    Http,
    /// The answer's body is larger than the limit.
    Body,
    /// The call took longer than the limit.
    Timeout,
}

impl fmt::Display for EgressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Url(reason) => write!(f, "refused URL: {reason}"),
            Self::Resolve => f.write_str("the name did not resolve"),
            Self::Address => f.write_str("the name resolves to an address that is not allowed"),
            Self::Connect => f.write_str("no address accepted a connection"),
            Self::Tls => f.write_str("the TLS handshake failed"),
            Self::Http => f.write_str("the HTTP exchange failed"),
            Self::Body => f.write_str("the answer is too large"),
            Self::Timeout => f.write_str("the call timed out"),
        }
    }
}

impl std::error::Error for EgressError {}

/// What a server answered. A redirect is an answer like any other: its `Location` is
/// returned, never followed.
#[derive(Debug, Clone)]
pub struct Answer {
    /// The status code.
    pub status: u16,
    /// The `Location` header, when there is one.
    pub location: Option<String>,
    /// The body, at most the client's limit.
    pub body: Bytes,
}

/// Settings of a [`GuardedClient`].
#[derive(Debug, Clone)]
pub struct GuardedClientBuilder {
    allowed_private_ranges: Vec<Cidr>,
    resolver: Resolver,
    extra_ca_pem: Option<Vec<u8>>,
    max_body: usize,
    timeout: Duration,
}

impl GuardedClientBuilder {
    /// Private ranges a call may reach; every other private or reserved address is refused.
    pub fn allowed_private_ranges(mut self, ranges: Vec<Cidr>) -> Self {
        self.allowed_private_ranges = ranges;
        self
    }

    /// How names are resolved.
    pub fn resolver(mut self, resolver: Resolver) -> Self {
        self.resolver = resolver;
        self
    }

    /// PEM certificates trusted in addition to the system roots.
    pub fn extra_ca_pem(mut self, pem: Option<Vec<u8>>) -> Self {
        self.extra_ca_pem = pem;
        self
    }

    /// The largest answer body read; a larger one fails the call.
    pub fn max_body(mut self, bytes: usize) -> Self {
        self.max_body = bytes;
        self
    }

    /// The longest one call may take, from resolution to the last byte of the answer.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The client, trusting the system roots and the extra certificates.
    pub fn build(self) -> Result<GuardedClient, String> {
        let mut roots = RootCertStore::empty();
        let native = rustls_native_certs::load_native_certs();
        roots.add_parsable_certificates(native.certs);
        if let Some(pem) = &self.extra_ca_pem {
            for cert in CertificateDer::pem_slice_iter(pem) {
                let cert = cert.map_err(|error| format!("extra CA file: {error}"))?;
                roots
                    .add(cert)
                    .map_err(|error| format!("extra CA file: {error}"))?;
            }
        }
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|error| format!("TLS setup: {error}"))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(GuardedClient {
            settings: self,
            tls: TlsConnector::from(Arc::new(config)),
        })
    }
}

/// An HTTPS client that reaches only public addresses and the operator's allowed ranges.
/// Every resolved address of a name is checked and the connection goes to a checked
/// address, so a name cannot be rebound between the check and the call.
#[derive(Clone)]
pub struct GuardedClient {
    settings: GuardedClientBuilder,
    tls: TlsConnector,
}

impl GuardedClient {
    /// A builder with no allowed private range, the system resolver, a 256 KiB answer
    /// limit and a 5 s time limit.
    pub fn builder() -> GuardedClientBuilder {
        GuardedClientBuilder {
            allowed_private_ranges: Vec::new(),
            resolver: Resolver::System,
            extra_ca_pem: None,
            max_body: DEFAULT_MAX_BODY,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// The URL as a target this client may call; an IP literal is checked here, a name
    /// when it is resolved.
    pub fn target(&self, url: &str) -> Result<Target, EgressError> {
        Target::parse(url, &self.settings.allowed_private_ranges).map_err(EgressError::Url)
    }

    /// Sends one request with `headers` and `body` and returns the answer, whatever its
    /// status. `Host` and `Connection: close` are set here.
    pub async fn send(
        &self,
        target: &Target,
        method: Method,
        headers: &[(&str, &str)],
        body: Bytes,
    ) -> Result<Answer, EgressError> {
        tokio::time::timeout(
            self.settings.timeout,
            self.exchange(target, method, headers, body),
        )
        .await
        .map_err(|_| EgressError::Timeout)?
    }

    async fn addresses(&self, target: &Target) -> Result<Vec<IpAddr>, EgressError> {
        match &target.host {
            Host::Ipv4(ip) => Ok(vec![IpAddr::V4(*ip)]),
            Host::Ipv6(ip) => Ok(vec![IpAddr::V6(*ip)]),
            Host::Domain(name) => {
                let found = self
                    .settings
                    .resolver
                    .lookup(name)
                    .await
                    .map_err(|_| EgressError::Resolve)?;
                let ranges = &self.settings.allowed_private_ranges;
                if found.iter().all(|ip| permitted(*ip, ranges)) {
                    Ok(found)
                } else {
                    Err(EgressError::Address)
                }
            }
        }
    }

    async fn exchange(
        &self,
        target: &Target,
        method: Method,
        headers: &[(&str, &str)],
        body: Bytes,
    ) -> Result<Answer, EgressError> {
        let mut stream = None;
        for ip in self.addresses(target).await? {
            if let Ok(connected) = TcpStream::connect(SocketAddr::new(ip, PORT)).await {
                stream = Some(connected);
                break;
            }
        }
        let stream = stream.ok_or(EgressError::Connect)?;
        let server_name = match &target.host {
            Host::Domain(name) => {
                ServerName::try_from(name.clone()).map_err(|_| EgressError::Tls)?
            }
            Host::Ipv4(ip) => ServerName::IpAddress(IpAddr::V4(*ip).into()),
            Host::Ipv6(ip) => ServerName::IpAddress(IpAddr::V6(*ip).into()),
        };
        let tls = self
            .tls
            .connect(server_name, stream)
            .await
            .map_err(|_| EgressError::Tls)?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|_| EgressError::Http)?;
        let driver = tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut request = Request::builder()
            .method(method)
            .uri(&target.path_and_query)
            .header(HOST, target.authority())
            .header(CONNECTION, "close");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request
            .body(Full::new(body))
            .map_err(|_| EgressError::Http)?;
        let outcome = async {
            let response = sender
                .send_request(request)
                .await
                .map_err(|_| EgressError::Http)?;
            let status = response.status().as_u16();
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let body = Limited::new(response.into_body(), self.settings.max_body)
                .collect()
                .await
                .map_err(|_| EgressError::Body)?
                .to_bytes();
            Ok(Answer {
                status,
                location,
                body,
            })
        }
        .await;
        driver.abort();
        outcome
    }
}
