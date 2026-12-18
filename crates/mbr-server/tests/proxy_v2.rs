//! Contract `tls-listener.md` obligations 4-5: the PROXY protocol v2 parser and the listener's
//! trusted-peer behaviour.
#![cfg(feature = "tls")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use axum::routing::get;
use mbr_server::tls::proxy::{MAX_HEADER_LEN, Parsed, ProxyError, ProxyHeader, parse_v2};
use mbr_server::tls::{TlsAcceptorConfig, TlsListener};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::Notify;

const SIG: &[u8] = b"\r\n\r\n\0\r\nQUIT\n";

fn v2(cmd: u8, fam_proto: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = SIG.to_vec();
    out.push(0x20 | cmd);
    out.push(fam_proto);
    let len = u16::try_from(payload.len()).unwrap();
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn inet4(src: SocketAddr, dst: SocketAddr) -> Vec<u8> {
    let (IpAddr::V4(s), IpAddr::V4(d)) = (src.ip(), dst.ip()) else {
        unreachable!()
    };
    let mut p = Vec::new();
    p.extend_from_slice(&s.octets());
    p.extend_from_slice(&d.octets());
    p.extend_from_slice(&src.port().to_be_bytes());
    p.extend_from_slice(&dst.port().to_be_bytes());
    p
}

fn inet6(src: SocketAddr, dst: SocketAddr) -> Vec<u8> {
    let (IpAddr::V6(s), IpAddr::V6(d)) = (src.ip(), dst.ip()) else {
        unreachable!()
    };
    let mut p = Vec::new();
    p.extend_from_slice(&s.octets());
    p.extend_from_slice(&d.octets());
    p.extend_from_slice(&src.port().to_be_bytes());
    p.extend_from_slice(&dst.port().to_be_bytes());
    p
}

fn addr4(a: [u8; 4], port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::from(a)), port)
}

// ---- unit vectors ---------------------------------------------------------------------------

#[test]
fn ipv4_proxy_header() {
    let src = addr4([203, 0, 113, 9], 4242);
    let dst = addr4([10, 0, 0, 1], 443);
    let mut bytes = v2(1, 0x11, &inet4(src, dst));
    bytes.extend_from_slice(b"\x16\x03\x01"); // start of a TLS record: surplus
    let parsed = parse_v2(&bytes).unwrap();
    assert_eq!(
        parsed,
        Parsed::Complete {
            header: ProxyHeader::Proxy { src, dst },
            consumed: 16 + 12,
        }
    );
}

#[test]
fn ipv6_proxy_header() {
    let src = SocketAddr::new(
        IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 7)),
        51000,
    );
    let dst = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 443);
    let parsed = parse_v2(&v2(1, 0x21, &inet6(src, dst))).unwrap();
    assert_eq!(
        parsed,
        Parsed::Complete {
            header: ProxyHeader::Proxy { src, dst },
            consumed: 16 + 36,
        }
    );
}

#[test]
fn local_command_and_unspec_family() {
    assert_eq!(
        parse_v2(&v2(0, 0x00, &[])).unwrap(),
        Parsed::Complete {
            header: ProxyHeader::Local,
            consumed: 16
        }
    );
    // LOCAL may still carry (ignored) address bytes.
    assert_eq!(
        parse_v2(&v2(0, 0x11, &[0; 12])).unwrap(),
        Parsed::Complete {
            header: ProxyHeader::Local,
            consumed: 28
        }
    );
    // PROXY with AF_UNSPEC: addresses unknown, treated as LOCAL.
    assert_eq!(
        parse_v2(&v2(1, 0x00, &[0; 4])).unwrap(),
        Parsed::Complete {
            header: ProxyHeader::Local,
            consumed: 20
        }
    );
}

#[test]
fn tlvs_are_skipped() {
    let src = addr4([198, 51, 100, 2], 1000);
    let dst = addr4([10, 0, 0, 1], 443);
    let mut payload = inet4(src, dst);
    // PP2_TYPE_ALPN (0x01) length 2 "h2", then PP2_TYPE_NOOP (0x04) length 3.
    payload.extend_from_slice(&[0x01, 0x00, 0x02, b'h', b'2', 0x04, 0x00, 0x03, 0, 0, 0]);
    let total = 16 + payload.len();
    let parsed = parse_v2(&v2(1, 0x11, &payload)).unwrap();
    assert_eq!(
        parsed,
        Parsed::Complete {
            header: ProxyHeader::Proxy { src, dst },
            consumed: total,
        }
    );
}

#[test]
fn v1_text_is_refused() {
    let err = parse_v2(b"PROXY TCP4 1.2.3.4 5.6.7.8 1 2\r\n").unwrap_err();
    assert_eq!(err, ProxyError::V1NotSupported);
    assert_eq!(err.code(), "proxy_v1_not_supported");
    assert_eq!(parse_v2(b"PROXY ").unwrap_err(), ProxyError::V1NotSupported);
}

#[test]
fn bad_signature_and_version() {
    assert_eq!(
        parse_v2(b"\x16\x03\x01\x00\xf5").unwrap_err(),
        ProxyError::BadSignature
    );
    assert_eq!(
        parse_v2(b"GET / HTTP/1.1\r\n").unwrap_err(),
        ProxyError::BadSignature
    );
    let mut bytes = v2(1, 0x11, &[0; 12]);
    bytes[12] = 0x31; // version 3
    assert_eq!(parse_v2(&bytes).unwrap_err(), ProxyError::BadVersion(3));
    let mut bytes = v2(1, 0x11, &[0; 12]);
    bytes[12] = 0x27; // command 7
    assert_eq!(parse_v2(&bytes).unwrap_err(), ProxyError::BadCommand(7));
}

#[test]
fn unsupported_families_and_protocols() {
    // AF_UNIX / STREAM
    assert_eq!(
        parse_v2(&v2(1, 0x31, &[0; 216])).unwrap_err(),
        ProxyError::Unsupported {
            family: 3,
            protocol: 1
        }
    );
    // AF_INET / DGRAM
    assert_eq!(
        parse_v2(&v2(1, 0x12, &[0; 12])).unwrap_err(),
        ProxyError::Unsupported {
            family: 1,
            protocol: 2
        }
    );
    // AF_INET with too few address bytes.
    assert_eq!(
        parse_v2(&v2(1, 0x11, &[0; 8])).unwrap_err(),
        ProxyError::BadLength { family: 1, len: 8 }
    );
}

#[test]
fn truncated_reports_what_is_needed() {
    let full = v2(
        1,
        0x11,
        &inet4(addr4([1, 2, 3, 4], 1), addr4([5, 6, 7, 8], 2)),
    );
    assert_eq!(parse_v2(&[]).unwrap(), Parsed::Incomplete { need: 16 });
    assert_eq!(
        parse_v2(&full[..5]).unwrap(),
        Parsed::Incomplete { need: 16 }
    );
    assert_eq!(
        parse_v2(&full[..15]).unwrap(),
        Parsed::Incomplete { need: 16 }
    );
    assert_eq!(
        parse_v2(&full[..16]).unwrap(),
        Parsed::Incomplete { need: 28 }
    );
    assert_eq!(
        parse_v2(&full[..27]).unwrap(),
        Parsed::Incomplete { need: 28 }
    );
    assert!(matches!(parse_v2(&full).unwrap(), Parsed::Complete { .. }));
}

#[test]
fn oversize_is_refused_before_reading_it() {
    let mut bytes = SIG.to_vec();
    bytes.extend_from_slice(&[0x21, 0x11, 0xff, 0xff]);
    let err = parse_v2(&bytes).unwrap_err();
    assert_eq!(err, ProxyError::TooLong(16 + 0xffff));
    const { assert!(MAX_HEADER_LEN < 16 + 0xffff) };
}

// ---- integration ----------------------------------------------------------------------------

async fn peer(ConnectInfo(addr): ConnectInfo<SocketAddr>) -> String {
    addr.to_string()
}

struct Server {
    addr: SocketAddr,
    trigger: Arc<Notify>,
    task: tokio::task::JoinHandle<Result<(), mbr_server::ServeError>>,
    client_tls: Arc<rustls::ClientConfig>,
}

async fn start(trusted: &str) -> Server {
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let cfg = TlsAcceptorConfig::from_pem(
        cert.cert.pem().as_bytes(),
        cert.signing_key.serialize_pem().as_bytes(),
    )
    .unwrap()
    .handshake_timeout(Duration::from_millis(500))
    .proxy_protocol_trusted(vec![trusted.parse().unwrap()]);
    let listener = TlsListener::bind("127.0.0.1:0".parse().unwrap(), cfg)
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(Notify::new());
    let trigger = Arc::clone(&shutdown);
    let router = Router::new().route("/peer", get(peer));
    let task = tokio::spawn(async move {
        mbr_server::serve(listener, router, async move { shutdown.notified().await }).await
    });

    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.cert.der().clone()).unwrap();
    let client_tls = Arc::new(
        rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth(),
    );
    Server {
        addr,
        trigger,
        task,
        client_tls,
    }
}

impl Server {
    async fn stop(self) {
        self.trigger.notify_one();
        tokio::time::timeout(Duration::from_secs(5), self.task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }

    /// Optionally write `prefix`, then TLS-handshake and `GET /peer`.
    async fn get_peer(&self, prefix: &[u8]) -> std::io::Result<String> {
        let mut tcp = TcpStream::connect(self.addr).await?;
        if !prefix.is_empty() {
            tcp.write_all(prefix).await?;
        }
        let connector = tokio_rustls::TlsConnector::from(Arc::clone(&self.client_tls));
        let name = rustls::pki_types::ServerName::try_from("localhost").unwrap();
        let mut tls = connector.connect(name, tcp).await?;
        tls.write_all(b"GET /peer HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await?;
        let mut raw = Vec::new();
        tls.read_to_end(&mut raw).await?;
        let text = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = text
            .split_once("\r\n\r\n")
            .ok_or_else(|| std::io::Error::other(format!("no header terminator in {text:?}")))?;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        Ok(body.to_owned())
    }
}

#[tokio::test]
async fn trusted_peer_with_header_sees_the_proxied_source() {
    let server = start("127.0.0.0/8").await;
    let src = addr4([203, 0, 113, 9], 4242);
    let dst = addr4([10, 0, 0, 1], 443);
    let header = v2(1, 0x11, &inet4(src, dst));
    assert_eq!(server.get_peer(&header).await.unwrap(), "203.0.113.9:4242");

    // LOCAL: the LB's own health check keeps the TCP peer.
    let body = server.get_peer(&v2(0, 0x00, &[])).await.unwrap();
    assert!(body.starts_with("127.0.0.1:"), "{body}");
    server.stop().await;
}

#[tokio::test]
async fn untrusted_peer_is_closed_before_any_read() {
    let server = start("10.0.0.0/8").await;
    let src = addr4([203, 0, 113, 9], 4242);
    let header = v2(1, 0x11, &inet4(src, addr4([10, 0, 0, 1], 443)));
    let err = tokio::time::timeout(Duration::from_secs(5), server.get_peer(&header))
        .await
        .expect("connection is closed promptly")
        .unwrap_err();
    assert!(
        matches!(
            err.kind(),
            std::io::ErrorKind::UnexpectedEof
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::InvalidData
        ),
        "{err:?}"
    );
    server.stop().await;
}

#[tokio::test]
async fn trusted_peer_without_header_is_closed() {
    let server = start("127.0.0.0/8").await;
    // Straight to TLS: the ClientHello is not a PROXY header.
    let err = tokio::time::timeout(Duration::from_secs(5), server.get_peer(&[]))
        .await
        .expect("connection is closed promptly")
        .unwrap_err();
    assert!(err.kind() != std::io::ErrorKind::TimedOut, "{err:?}");
    // And the listener keeps serving.
    let header = v2(
        1,
        0x11,
        &inet4(addr4([198, 51, 100, 7], 1), addr4([10, 0, 0, 1], 443)),
    );
    assert_eq!(server.get_peer(&header).await.unwrap(), "198.51.100.7:1");
    server.stop().await;
}
