//! Spec 051: idle and silent connections are closed, open requests are not, and
//! `max_connections` makes accepting wait.
//!
//! Connections are in-memory pipes and the clock is paused, so it only moves when every task is
//! waiting for a timer: ten minutes pass at once, and always in the same order.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::response::Response;
use axum::routing::get;
use bytes::Bytes;
use http_body_util::{BodyExt as _, Empty};
use hyper::client::conn::{http1, http2};
use hyper_util::rt::{TokioExecutor, TokioIo};
use mbr_server::{Accept, ServeOptions, serve_with};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream, duplex};
use tokio::sync::{Mutex, Notify, mpsc};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

const TEN_MINUTES: Duration = Duration::from_secs(600);
const BIG: usize = 1024 * 1024;

const PREFACE_AND_SETTINGS: &[u8] =
    b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\x00\x00\x00\x04\x00\x00\x00\x00\x00";
/// HEADERS on stream 1, `END_HEADERS | END_STREAM`: `GET http://x/slow`.
const GET_SLOW: &[u8] = b"\x00\x00\x0c\x01\x05\x00\x00\x00\x01\x82\x86\x01\x01x\x04\x05/slow";

const DATA: u8 = 0;
const PING: u8 = 6;
const GO_AWAY: u8 = 7;
const ACK: u8 = 1;

struct Pipes {
    rx: Mutex<mpsc::UnboundedReceiver<DuplexStream>>,
    accepted: Arc<AtomicUsize>,
}

impl Accept for Pipes {
    type Io = DuplexStream;

    async fn accept(&self) -> io::Result<(Self::Io, SocketAddr)> {
        let next = self.rx.lock().await.recv().await;
        let Some(io) = next else {
            return std::future::pending().await;
        };
        self.accepted.fetch_add(1, Ordering::SeqCst);
        Ok((io, self.local_addr()?))
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(([127, 0, 0, 1], 1).into())
    }
}

struct Server {
    tx: mpsc::UnboundedSender<DuplexStream>,
    accepted: Arc<AtomicUsize>,
    stop: Arc<Notify>,
    task: JoinHandle<()>,
}

impl Server {
    fn start(opts: ServeOptions) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let accepted = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(Notify::new());
        let listener = Pipes {
            rx: Mutex::new(rx),
            accepted: Arc::clone(&accepted),
        };
        let stopped = Arc::clone(&stop);
        let task = tokio::spawn(async move {
            serve_with(
                listener,
                router(),
                async move { stopped.notified().await },
                opts,
            )
            .await
            .unwrap();
        });
        Self {
            tx,
            accepted,
            stop,
            task,
        }
    }

    fn connect(&self) -> DuplexStream {
        let (client, server) = duplex(16 * 1024);
        self.tx.send(server).unwrap();
        client
    }

    async fn http1(&self) -> http1::SendRequest<Empty<Bytes>> {
        let (send, conn) = http1::handshake(TokioIo::new(self.connect()))
            .await
            .unwrap();
        tokio::spawn(conn.with_upgrades());
        send
    }

    /// A client that answers pings, plus the task that ends when its connection does.
    async fn http2(&self) -> (http2::SendRequest<Empty<Bytes>>, JoinHandle<()>) {
        let io = TokioIo::new(self.connect());
        let (send, conn) = http2::handshake(TokioExecutor::new(), io).await.unwrap();
        let ended = tokio::spawn(async move {
            let _ = conn.await;
        });
        (send, ended)
    }

    fn accepted(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }
}

fn router() -> Router {
    Router::new()
        .route("/", get(|| async { "ok" }))
        .route(
            "/slow",
            get(|| async {
                sleep(TEN_MINUTES).await;
                "done"
            }),
        )
        .route("/big", get(|| async { vec![7_u8; BIG] }))
        .route("/echo", get(echo))
}

async fn echo(req: Request) -> Response {
    tokio::spawn(async move {
        let mut io = TokioIo::new(hyper::upgrade::on(req).await.unwrap());
        let (mut read, mut write) = tokio::io::split(&mut io);
        let _ = tokio::io::copy(&mut read, &mut write).await;
    });
    Response::builder()
        .status(101)
        .header("connection", "upgrade")
        .header("upgrade", "echo")
        .body(Body::empty())
        .unwrap()
}

fn request(path: &str) -> hyper::Request<Empty<Bytes>> {
    hyper::Request::get(format!("http://x{path}"))
        .header("host", "x")
        .body(Empty::new())
        .unwrap()
}

/// One frame's type, flags and payload, or `None` once the connection is closed.
async fn frame(io: &mut DuplexStream) -> Option<(u8, u8, Vec<u8>)> {
    let mut head = [0; 9];
    io.read_exact(&mut head).await.ok()?;
    let len = u32::from_be_bytes([0, head[0], head[1], head[2]]);
    let mut payload = vec![0; usize::try_from(len).unwrap()];
    io.read_exact(&mut payload).await.ok()?;
    Some((head[3], head[4], payload))
}

#[track_caller]
fn assert_about(elapsed: Duration, secs: u64) {
    let want = Duration::from_secs(secs);
    assert!(
        elapsed >= want && elapsed < want + Duration::from_secs(1),
        "expected about {want:?}, got {elapsed:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn http2_silence_after_settings_is_closed_after_the_ping_timeout() {
    let server = Server::start(ServeOptions::default());
    let start = Instant::now();
    let mut io = server.connect();
    io.write_all(PREFACE_AND_SETTINGS).await.unwrap();
    while frame(&mut io).await.is_some() {}
    assert_about(start.elapsed(), 40);
}

#[tokio::test(start_paused = true)]
async fn http2_peer_that_stops_answering_is_dropped_mid_response() {
    let server = Server::start(ServeOptions::default().idle_timeout(None));
    let start = Instant::now();
    let mut io = server.connect();
    io.write_all(PREFACE_AND_SETTINGS).await.unwrap();
    io.write_all(GET_SLOW).await.unwrap();
    while let Some((kind, ..)) = frame(&mut io).await {
        assert_ne!(kind, DATA);
    }
    assert_about(start.elapsed(), 40);
}

#[tokio::test(start_paused = true)]
async fn http2_that_answers_pings_but_opens_no_stream_is_closed_after_the_idle_time() {
    let server = Server::start(ServeOptions::default());
    let start = Instant::now();
    let (_send, ended) = server.http2().await;
    ended.await.unwrap();
    assert_about(start.elapsed(), 60);
}

#[tokio::test(start_paused = true)]
async fn idle_http2_peer_that_ignores_go_away_is_cut_off() {
    let server = Server::start(ServeOptions::default());
    let start = Instant::now();
    let mut io = server.connect();
    io.write_all(PREFACE_AND_SETTINGS).await.unwrap();
    let mut told_at = None;
    while let Some((kind, flags, payload)) = frame(&mut io).await {
        if kind == GO_AWAY {
            told_at.get_or_insert_with(|| start.elapsed());
        }
        if kind == PING && flags & ACK == 0 && told_at.is_none() {
            let mut pong = vec![0, 0, 8, PING, ACK, 0, 0, 0, 0];
            pong.extend(payload);
            io.write_all(&pong).await.unwrap();
        }
    }
    assert_about(told_at.expect("a GOAWAY frame"), 60);
    assert_about(start.elapsed(), 70);
}

#[tokio::test(start_paused = true)]
async fn the_idle_time_starts_over_after_each_request() {
    let server = Server::start(ServeOptions::default());
    let start = Instant::now();
    let (mut send, ended) = server.http2().await;
    for _ in 0..3 {
        sleep(Duration::from_secs(50)).await;
        let reply = send.send_request(request("/")).await.unwrap();
        assert_eq!(reply.into_body().collect().await.unwrap().to_bytes(), "ok");
    }
    ended.await.unwrap();
    assert_about(start.elapsed(), 210);
}

#[tokio::test(start_paused = true)]
async fn http1_is_closed_after_the_idle_time() {
    let server = Server::start(ServeOptions::default().idle_timeout(Duration::from_secs(5)));
    let start = Instant::now();
    let mut io = server.connect();
    io.write_all(b"GET / HTTP/1.1\r\nhost: x\r\n\r\n")
        .await
        .unwrap();
    let mut reply = Vec::new();
    io.read_to_end(&mut reply).await.unwrap();
    assert!(reply.ends_with(b"ok"));
    assert_about(start.elapsed(), 5);
}

#[tokio::test(start_paused = true)]
async fn idle_closing_and_pings_can_be_turned_off() {
    let opts = ServeOptions::default()
        .idle_timeout(None)
        .http2_ping_interval(None);
    let server = Server::start(opts);
    let mut io = server.connect();
    io.write_all(PREFACE_AND_SETTINGS).await.unwrap();
    let read = async { while frame(&mut io).await.is_some() {} };
    assert!(tokio::time::timeout(TEN_MINUTES, read).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_long_response_is_not_cut_off() {
    let server = Server::start(ServeOptions::default());
    let start = Instant::now();
    let mut one = server.http1().await;
    let (mut two, _ended) = server.http2().await;
    let (one, two) = tokio::join!(
        one.send_request(request("/slow")),
        two.send_request(request("/slow"))
    );
    for reply in [one.unwrap(), two.unwrap()] {
        let body = reply.into_body().collect().await.unwrap();
        assert_eq!(body.to_bytes(), "done");
    }
    assert_about(start.elapsed(), 600);
}

/// The handler is long done, but most of its response still waits for the client.
#[tokio::test(start_paused = true)]
async fn a_response_the_client_leaves_unread_is_not_cut_off() {
    let server = Server::start(ServeOptions::default());
    let mut one = server.http1().await;
    let (mut two, _ended) = server.http2().await;
    let one = one.send_request(request("/big")).await.unwrap();
    let two = two.send_request(request("/big")).await.unwrap();
    sleep(TEN_MINUTES).await;
    for reply in [one, two] {
        let body = reply.into_body().collect().await.unwrap();
        assert_eq!(body.to_bytes().len(), BIG);
    }
}

#[tokio::test(start_paused = true)]
async fn a_connection_above_the_limit_is_served_once_another_closes() {
    let server = Server::start(ServeOptions::default().max_connections(2));
    let mut first = server.http1().await;
    let (mut second, _ended) = server.http2().await;
    first.send_request(request("/")).await.unwrap();
    second.send_request(request("/")).await.unwrap();

    let mut third = server.http1().await;
    let third = tokio::spawn(async move { third.send_request(request("/")).await });
    // The paused clock moves only once nothing else can run, so the third is really waiting.
    sleep(Duration::from_secs(1)).await;
    assert_eq!(server.accepted(), 2);
    assert!(!third.is_finished());

    drop(first);
    assert_eq!(third.await.unwrap().unwrap().status(), 200);
    assert_eq!(server.accepted(), 3);
}

#[tokio::test(start_paused = true)]
async fn an_upgraded_connection_stays_open_and_keeps_its_slot() {
    let server = Server::start(ServeOptions::default().max_connections(1));
    let mut send = server.http1().await;
    let mut upgrade = request("/echo");
    let headers = upgrade.headers_mut();
    headers.insert("connection", "upgrade".parse().unwrap());
    headers.insert("upgrade", "echo".parse().unwrap());
    let reply = send.send_request(upgrade).await.unwrap();
    assert_eq!(reply.status(), 101);
    let mut socket = TokioIo::new(hyper::upgrade::on(reply).await.unwrap());

    let mut next = server.http1().await;
    let next = tokio::spawn(async move { next.send_request(request("/")).await });
    sleep(TEN_MINUTES).await;
    socket.write_all(b"ping").await.unwrap();
    let mut back = [0; 4];
    socket.read_exact(&mut back).await.unwrap();
    assert_eq!(&back, b"ping");
    assert_eq!(server.accepted(), 1);

    drop(socket);
    assert_eq!(next.await.unwrap().unwrap().status(), 200);
}

#[tokio::test(start_paused = true)]
async fn shutdown_does_not_wait_for_a_free_slot() {
    let server = Server::start(ServeOptions::default().max_connections(1));
    let mut only = server.http1().await;
    only.send_request(request("/")).await.unwrap();
    let start = Instant::now();
    server.stop.notify_one();
    server.task.await.unwrap();
    assert_about(start.elapsed(), 0);
}
