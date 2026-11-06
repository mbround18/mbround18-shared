//! Raw HTTP/1.1 client over `tokio::net::TcpStream`, so the tests observe connection-level
//! behaviour (refused, closed, half-sent) that a pooled client would hide.
#![allow(dead_code)]

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

/// A parsed HTTP/1.1 response.
#[derive(Debug)]
pub(crate) struct Reply {
    pub status: u16,
    pub body: String,
}

/// `GET path` with `Connection: close`; reads to EOF.
pub(crate) async fn get(addr: SocketAddr, path: &str) -> std::io::Result<Reply> {
    let mut stream = TcpStream::connect(addr).await?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await?;
    read_reply(&mut stream).await
}

/// Read a complete response from `stream` until EOF.
pub(crate) async fn read_reply(stream: &mut TcpStream) -> std::io::Result<Reply> {
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| std::io::Error::other(format!("no header terminator in {text:?}")))?;
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| std::io::Error::other(format!("bad status line in {head:?}")))?;
    Ok(Reply {
        status,
        body: body.to_owned(),
    })
}

/// Keep connecting until the listener is gone; panics if it never goes away.
pub(crate) async fn until_refused(addr: SocketAddr) {
    for _ in 0..10_000 {
        match TcpStream::connect(addr).await {
            Ok(_) => tokio::task::yield_now().await,
            Err(_) => return,
        }
    }
    panic!("{addr} kept accepting connections after shutdown");
}
