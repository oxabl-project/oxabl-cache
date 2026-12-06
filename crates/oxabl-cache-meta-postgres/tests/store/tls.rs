//! What a failed TLS handshake with the database says.

use oxabl_cache_core::Error;
use oxabl_cache_meta_postgres::{PostgresOptions, PostgresStore};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

/// A server that accepts Postgres's TLS request and then shows a certificate no public
/// root signed, as a database behind an unexpected certificate would.
async fn untrusted_tls_endpoint() -> u16 {
    let issued = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).expect("cert");
    let cert = CertificateDer::from(issued.cert.der().to_vec());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(issued.signing_key.serialize_der()));
    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .expect("server config");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut ssl_request = [0u8; 8];
        socket
            .read_exact(&mut ssl_request)
            .await
            .expect("ssl request");
        socket.write_all(b"S").await.expect("accept tls");
        let _ = acceptor.accept(socket).await;
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_certificate_is_named_in_the_error() {
    let port = untrusted_tls_endpoint().await;
    let mut options = PostgresOptions::new(format!(
        "postgres://oxabl:fake-password-0001@localhost:{port}/oxabl"
    ));
    options.connect_timeout = Duration::from_secs(5);
    let Err(error) = PostgresStore::connect(&options).await else {
        panic!("a database behind an untrusted certificate was accepted");
    };
    let Error::Unavailable(message) = error else {
        panic!("expected unavailable, got {error:?}");
    };
    assert!(
        message.contains("error performing TLS handshake"),
        "{message}"
    );
    assert!(
        message.contains("invalid peer certificate"),
        "the cause is missing: {message}"
    );
    assert!(
        !message.contains("fake-password-0001"),
        "the password leaked: {message}"
    );
}
