//! A fake event receiver: an HTTPS endpoint, on a thread of its own, that records every
//! request of the server's event sink and answers with the status the test chooses.

use crate::idp::ca::TestCa;
use aws_lc_rs::hmac;
use rustls::ServerConfig;
use serde_json::Value;
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_rustls::TlsAcceptor;

const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 4 * 1024 * 1024;

/// What the receiver answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// This status and an empty body.
    Status(u16),
    /// `302 Found` to this location.
    Redirect(String),
    /// 200, after holding the request this long; the request is recorded when it arrives.
    Stall(Duration),
}

/// One request the receiver got, and the status it answered.
#[derive(Debug, Clone)]
pub struct Delivery {
    pub method: String,
    pub path: String,
    /// Header names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub status: u16,
    /// When the request had arrived whole.
    pub at: Instant,
}

impl Delivery {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    /// The events of the body.
    pub fn events(&self) -> Vec<Value> {
        self.json()["events"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    /// Whether `oxabl-cache-signature` is `v1=` and the hex HMAC-SHA256 under `secret` of
    /// `oxabl-cache-timestamp`, a dot and the raw body, as protocol.md documents.
    pub fn signed_by(&self, secret: &str) -> bool {
        let (Some(timestamp), Some(signature)) = (
            self.header("oxabl-cache-timestamp"),
            self.header("oxabl-cache-signature"),
        ) else {
            return false;
        };
        let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
        let mut signed = timestamp.as_bytes().to_vec();
        signed.push(b'.');
        signed.extend_from_slice(&self.body);
        let tag = hmac::sign(&key, &signed);
        let hex: String = tag
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        signature == format!("v1={hex}")
    }
}

#[derive(Default)]
struct State {
    scripted: VecDeque<Reply>,
    default: Option<Reply>,
    deliveries: Vec<Delivery>,
    connections: usize,
}

impl State {
    fn next_reply(&mut self) -> Reply {
        self.scripted
            .pop_front()
            .or_else(|| self.default.clone())
            .unwrap_or(Reply::Status(200))
    }
}

/// The receiver. Dropping it stops serving.
pub struct Receiver {
    state: Arc<Mutex<State>>,
    stop: watch::Sender<bool>,
}

fn respond(reply: &Reply) -> (u16, Vec<u8>) {
    let (status, extra) = match reply {
        Reply::Status(status) => (*status, String::new()),
        Reply::Redirect(location) => (302, format!("Location: {location}\r\n")),
        Reply::Stall(_) => (200, String::new()),
    };
    let text =
        format!("HTTP/1.1 {status} X\r\n{extra}Content-Length: 0\r\nConnection: close\r\n\r\n");
    (status, text.into_bytes())
}

async fn handle(
    state: Arc<Mutex<State>>,
    acceptor: TlsAcceptor,
    stream: tokio::net::TcpStream,
) -> Option<()> {
    let mut tls = acceptor.accept(stream).await.ok()?;
    let mut data = Vec::new();
    let mut buffer = [0u8; 4096];
    let end = loop {
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if data.len() > MAX_HEAD {
            return None;
        }
        let read = tls.read(&mut buffer).await.ok()?;
        if read == 0 {
            return None;
        }
        data.extend_from_slice(&buffer[..read]);
    };
    let head = String::from_utf8_lossy(&data[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().unwrap_or("").split(' ');
    let method = request_line.next().unwrap_or("").to_owned();
    let path = request_line.next().unwrap_or("").to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0)
        .min(MAX_BODY);
    let mut body = data[end..].to_vec();
    while body.len() < length {
        let read = tls.read(&mut buffer).await.ok()?;
        if read == 0 {
            return None;
        }
        body.extend_from_slice(&buffer[..read]);
    }
    body.truncate(length);
    let (reply, bytes) = {
        let mut state = state.lock().expect("receiver state");
        let reply = state.next_reply();
        let (status, bytes) = respond(&reply);
        state.deliveries.push(Delivery {
            method,
            path,
            headers,
            body,
            status,
            at: Instant::now(),
        });
        (reply, bytes)
    };
    if let Reply::Stall(hold) = reply {
        tokio::time::sleep(hold).await;
    }
    tls.write_all(&bytes).await.ok()?;
    tls.shutdown().await.ok()
}

async fn serve(
    state: Arc<Mutex<State>>,
    acceptor: TlsAcceptor,
    listener: std::net::TcpListener,
    mut stop: watch::Receiver<bool>,
) {
    let listener = TcpListener::from_std(listener).expect("the receiver's listener");
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { return };
                state.lock().expect("receiver state").connections += 1;
                tokio::spawn(handle(Arc::clone(&state), acceptor.clone(), stream));
            }
            _ = stop.changed() => return,
        }
    }
}

impl Receiver {
    /// Serves TLS on `addr` with a certificate of `ca` for `names` (DNS names or IP
    /// addresses), answering 200 until told otherwise.
    pub fn start(addr: SocketAddr, ca: &TestCa, names: &[&str]) -> Self {
        let (certs, key) = ca.issue(names);
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("protocols")
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .expect("certificate");
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = std::net::TcpListener::bind(addr).expect("bind the receiver");
        listener.set_nonblocking(true).expect("non-blocking");
        let state = Arc::new(Mutex::new(State::default()));
        let (stop, stopped) = watch::channel(false);
        let shared = Arc::clone(&state);
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("the receiver's runtime");
            runtime.block_on(serve(shared, acceptor, listener, stopped));
        });
        Self { state, stop }
    }

    /// Answers `reply` from now on, after any scripted replies.
    pub fn answer(&self, reply: Reply) {
        self.state.lock().expect("receiver state").default = Some(reply);
    }

    /// Answers `replies` to the next requests, in order.
    pub fn answer_next(&self, replies: Vec<Reply>) {
        self.state
            .lock()
            .expect("receiver state")
            .scripted
            .extend(replies);
    }

    pub fn deliveries(&self) -> Vec<Delivery> {
        self.state
            .lock()
            .expect("receiver state")
            .deliveries
            .clone()
    }

    /// The events of every request answered 2xx, in order.
    pub fn accepted(&self) -> Vec<Value> {
        self.deliveries()
            .iter()
            .filter(|delivery| (200..300).contains(&delivery.status))
            .flat_map(Delivery::events)
            .collect()
    }

    /// The accepted events of `kind`.
    pub fn accepted_of(&self, kind: &str) -> Vec<Value> {
        self.accepted()
            .into_iter()
            .filter(|event| event["kind"] == kind)
            .collect()
    }

    /// Connections accepted, whether or not a request followed.
    pub fn connections(&self) -> usize {
        self.state.lock().expect("receiver state").connections
    }

    /// Waits up to `timeout` for `condition` on the deliveries so far.
    pub fn wait_until(&self, timeout: Duration, condition: impl Fn(&Self) -> bool) -> bool {
        let started = Instant::now();
        while started.elapsed() < timeout {
            if condition(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        condition(self)
    }

    /// [`Self::wait_until`] for an asynchronous test: it sleeps without holding a worker.
    pub async fn settle(&self, timeout: Duration, condition: impl Fn(&Self) -> bool) -> bool {
        let started = Instant::now();
        while started.elapsed() < timeout {
            if condition(self) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        condition(self)
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
    }
}
