//! Contract `tls-listener.md` obligations 1-3: TLS 1.3 only, ALPN h2, handshake timeout and the
//! concurrent-handshake queue.
#![cfg(feature = "tls")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::routing::get;
use mbr_server::tls::{TlsAcceptorConfig, TlsError, TlsListener};
use tokio::io::AsyncReadExt as _;
use tokio::net::TcpStream;
use tokio::sync::Notify;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_millis(300);

struct Server {
    addr: SocketAddr,
    trigger: Arc<Notify>,
    task: tokio::task::JoinHandle<Result<(), mbr_server::ServeError>>,
    client: reqwest::Client,
}

fn cert() -> rcgen::CertifiedKey<rcgen::KeyPair> {
    rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap()
}

fn config(cert: &rcgen::CertifiedKey<rcgen::KeyPair>) -> TlsAcceptorConfig {
    TlsAcceptorConfig::from_pem(
        cert.cert.pem().as_bytes(),
        cert.signing_key.serialize_pem().as_bytes(),
    )
    .unwrap()
    .handshake_timeout(HANDSHAKE_TIMEOUT)
}

fn client(cert: &rcgen::CertifiedKey<rcgen::KeyPair>) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_pem(cert.cert.pem().as_bytes()).unwrap())
        .no_proxy()
}

async fn start(cfg: TlsAcceptorConfig, client: reqwest::Client) -> Server {
    let listener = TlsListener::bind("127.0.0.1:0".parse().unwrap(), cfg)
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(Notify::new());
    let trigger = Arc::clone(&shutdown);
    let router = Router::new().route("/", get(|| async { "secure" }));
    let task = tokio::spawn(async move {
        mbr_server::serve(listener, router, async move { shutdown.notified().await }).await
    });
    Server {
        addr,
        trigger,
        task,
        client,
    }
}

impl Server {
    fn url(&self) -> String {
        format!("https://localhost:{}/", self.addr.port())
    }

    async fn stop(self) {
        self.trigger.notify_one();
        tokio::time::timeout(Duration::from_secs(5), self.task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}

#[tokio::test]
async fn tls13_succeeds_tls12_is_refused_and_h2_negotiates() {
    let cert = cert();
    let server = start(config(&cert), client(&cert).build().unwrap()).await;

    let res = server.client.get(server.url()).send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.text().await.unwrap(), "secure");

    let tls12 = client(&cert)
        .max_tls_version(reqwest::tls::Version::TLS_1_2)
        .build()
        .unwrap();
    let err = tls12.get(server.url()).send().await.unwrap_err();
    assert!(err.is_connect() || err.is_request(), "{err:?}");

    let h2 = client(&cert).http2_prior_knowledge().build().unwrap();
    let res = h2.get(server.url()).send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.version(), http::Version::HTTP_2);

    server.stop().await;
}

#[tokio::test]
async fn silent_client_is_dropped_after_the_handshake_timeout() {
    let cert = cert();
    let server = start(config(&cert), client(&cert).build().unwrap()).await;

    let mut idle = TcpStream::connect(server.addr).await.unwrap();
    let mut buf = [0u8; 8];
    let closed = tokio::time::timeout(Duration::from_secs(5), idle.read(&mut buf))
        .await
        .expect("server drops the silent connection");
    assert!(matches!(closed, Ok(0) | Err(_)), "{closed:?}");

    let res = server.client.get(server.url()).send().await.unwrap();
    assert_eq!(res.status(), 200);
    server.stop().await;
}

#[tokio::test]
async fn excess_handshakes_queue_rather_than_fail() {
    let cert = cert();
    let cfg = config(&cert).max_concurrent_handshakes(1);
    let server = start(cfg, client(&cert).build().unwrap()).await;

    // Holds the only permit until the handshake timeout drops it.
    let mut stalled = TcpStream::connect(server.addr).await.unwrap();
    let started = tokio::time::Instant::now();
    let queued = {
        let client = server.client.clone();
        let url = server.url();
        tokio::spawn(async move { client.get(url).send().await })
    };

    let mut buf = [0u8; 8];
    let closed = tokio::time::timeout(Duration::from_secs(5), stalled.read(&mut buf))
        .await
        .expect("stalled connection is dropped");
    assert!(matches!(closed, Ok(0) | Err(_)), "{closed:?}");

    let res = tokio::time::timeout(Duration::from_secs(5), queued)
        .await
        .expect("queued handshake completes once the permit frees")
        .unwrap()
        .unwrap();
    assert_eq!(res.status(), 200);
    assert!(
        started.elapsed() >= HANDSHAKE_TIMEOUT,
        "the queued client cannot finish before the permit is released"
    );
    server.stop().await;
}

#[test]
fn pem_errors_are_configuration_errors() {
    let cert = cert();
    let err = TlsAcceptorConfig::from_pem(b"not pem", cert.signing_key.serialize_pem().as_bytes())
        .unwrap_err();
    assert!(matches!(err, TlsError::NoCertificates), "{err}");
    assert_eq!(err.code(), "tls_no_certificates");
    assert_eq!(mbr_config::StartError::from(err).exit_code(), 2);

    let err = TlsAcceptorConfig::from_pem(cert.cert.pem().as_bytes(), b"garbage").unwrap_err();
    assert!(
        matches!(
            err,
            TlsError::ParsePem {
                what: "private key",
                ..
            }
        ),
        "{err}"
    );

    let dir = tempfile::tempdir().unwrap();
    let err = TlsAcceptorConfig::from_pem_files(
        &dir.path().join("cert.pem"),
        &dir.path().join("key.pem"),
    )
    .unwrap_err();
    assert!(matches!(err, TlsError::ReadCert { .. }), "{err}");

    let cert_path = dir.path().join("cert.pem");
    let key_path = dir.path().join("key.pem");
    std::fs::write(&cert_path, cert.cert.pem()).unwrap();
    std::fs::write(&key_path, cert.signing_key.serialize_pem()).unwrap();
    let tls_cfg = mbr_config::types::TlsConfig {
        cert: cert_path,
        key: key_path,
        redirect_port: None,
        proxy_protocol_trusted: vec!["10.0.0.0/8".parse().unwrap()],
    };
    let cfg = TlsAcceptorConfig::from_config(&tls_cfg).unwrap();
    assert_eq!(cfg.trusted_proxies().len(), 1);
    cfg.build().unwrap();
}

#[tokio::test]
async fn bind_failure_is_a_dependency_error() {
    let cert = cert();
    let taken = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let err = TlsListener::bind(taken.local_addr().unwrap(), config(&cert))
        .await
        .unwrap_err();
    assert!(matches!(err, TlsError::Bind { .. }), "{err}");
    assert_eq!(mbr_config::StartError::from(err).exit_code(), 3);
}
