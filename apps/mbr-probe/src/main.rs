//! `mbr-probe live|ready`: a static HTTP healthcheck for distroless images (spec 009 US4).
//!
//! Plain HTTP/1.1 over `std::net`; no TLS, no async runtime. Exit 0 on 2xx, 1 on any
//! other status or connection failure, 2 on bad arguments. stdout is never written.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};

const DEFAULT_PORT: u16 = 8080;
const MAX_STATUS_LINE: u64 = 1024;

#[derive(Debug, Parser)]
#[command(
    name = "mbr-probe",
    version,
    about = "HTTP healthcheck for distroless images"
)]
struct Cli {
    #[command(subcommand)]
    command: Probe,
    /// Full `http://` URL; overrides --host/--port and the command's path.
    #[arg(long, global = true)]
    url: Option<String>,
    /// Host to connect to.
    #[arg(long, global = true, default_value = "127.0.0.1")]
    host: String,
    /// Port to connect to [default: $PORT, else 8080].
    #[arg(long, global = true)]
    port: Option<u16>,
    /// Connect + read deadline (500ms, 2s, 1m).
    #[arg(long, global = true, default_value = "2s", value_parser = humantime::parse_duration)]
    timeout: Duration,
}

#[derive(Clone, Copy, Debug, Subcommand)]
enum Probe {
    /// GET /healthz
    Live,
    /// GET /readyz
    Ready,
}

impl Probe {
    const fn path(self) -> &'static str {
        match self {
            Self::Live => "/healthz",
            Self::Ready => "/readyz",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Target {
    host: String,
    port: u16,
    path: String,
    /// Neither `--url`, `--port` nor `PORT` was given.
    defaulted: bool,
}

impl Target {
    fn url(&self) -> String {
        if self.host.contains(':') {
            format!("http://[{}]:{}{}", self.host, self.port, self.path)
        } else {
            format!("http://{}:{}{}", self.host, self.port, self.path)
        }
    }
}

/// `--url` > `--host`/`--port` > `PORT` > 8080.
fn resolve(cli: &Cli, env_port: Option<&str>) -> Result<Target, String> {
    if let Some(url) = &cli.url {
        return parse_url(url);
    }
    let (port, defaulted) = match (cli.port, env_port.filter(|p| !p.is_empty())) {
        (Some(p), _) => (p, false),
        (None, Some(p)) => (
            p.parse()
                .map_err(|_| format!("PORT is not a port number: {p:?}"))?,
            false,
        ),
        (None, None) => (DEFAULT_PORT, true),
    };
    Ok(Target {
        host: cli.host.clone(),
        port,
        path: cli.command.path().to_owned(),
        defaulted,
    })
}

fn parse_url(url: &str) -> Result<Target, String> {
    if url.starts_with("https://") {
        return Err("tls is not supported; probe the plain http PORT".to_owned());
    }
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("--url must start with http://: {url:?}"))?;
    let (authority, path) = rest.find('/').map_or((rest, "/"), |i| rest.split_at(i));
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, tail) = v6
            .split_once(']')
            .ok_or_else(|| format!("unclosed [ in --url: {url:?}"))?;
        (h, tail.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        }
    };
    if host.is_empty() {
        return Err(format!("--url has no host: {url:?}"));
    }
    let port = port.map_or(Ok(80), |p| {
        p.parse()
            .map_err(|_| format!("--url has a bad port: {url:?}"))
    })?;
    Ok(Target {
        host: host.to_owned(),
        port,
        path: path.to_owned(),
        defaulted: false,
    })
}

/// `HTTP/1.1 503 Service Unavailable` -> `(503, "Service Unavailable")`.
fn parse_status_line(line: &str) -> Result<(u16, &str), String> {
    let line = line.trim_end_matches(['\r', '\n']);
    let mut parts = line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    let code = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/") || code.len() != 3 {
        return Err(format!("not an HTTP status line: {line:?}"));
    }
    let code = code
        .parse()
        .map_err(|_| format!("not an HTTP status line: {line:?}"))?;
    Ok((code, parts.next().unwrap_or_default()))
}

#[derive(Debug)]
enum Failure {
    Timeout,
    Io(std::io::Error),
    Protocol(String),
}

fn remaining(deadline: Instant) -> Result<Duration, Failure> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or(Failure::Timeout)
}

fn io(e: std::io::Error) -> Failure {
    match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => Failure::Timeout,
        _ => Failure::Io(e),
    }
}

fn get(target: &Target, timeout: Duration) -> Result<(u16, String), Failure> {
    let deadline = Instant::now() + timeout;
    let addrs: Vec<SocketAddr> = (target.host.as_str(), target.port)
        .to_socket_addrs()
        .map_err(Failure::Io)?
        .collect();
    let mut last = None;
    let mut stream = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, remaining(deadline)?) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = Some(io(e)),
        }
    }
    let mut stream = stream.ok_or_else(|| {
        last.unwrap_or_else(|| Failure::Protocol("host resolved to no addresses".to_owned()))
    })?;
    stream
        .set_write_timeout(Some(remaining(deadline)?))
        .map_err(io)?;
    let host = if target.host.contains(':') {
        format!("[{}]", target.host)
    } else {
        target.host.clone()
    };
    write!(
        stream,
        "GET {} HTTP/1.1\r\nHost: {host}:{}\r\nUser-Agent: mbr-probe\r\nAccept: */*\r\nConnection: close\r\n\r\n",
        target.path, target.port
    )
    .map_err(io)?;
    stream
        .set_read_timeout(Some(remaining(deadline)?))
        .map_err(io)?;
    let mut line = String::new();
    let n = BufReader::new(stream.take(MAX_STATUS_LINE))
        .read_line(&mut line)
        .map_err(io)?;
    if n == 0 {
        return Err(Failure::Protocol(
            "connection closed before a response".to_owned(),
        ));
    }
    let (code, reason) = parse_status_line(&line).map_err(Failure::Protocol)?;
    Ok((code, reason.to_owned()))
}

fn failure_message(target: &Target, timeout: Duration, failure: &Failure) -> String {
    let url = target.url();
    match failure {
        Failure::Timeout => format!(
            "mbr-probe: GET {url}: timed out after {}",
            humantime::format_duration(timeout)
        ),
        Failure::Io(e) => {
            let what = match e.kind() {
                std::io::ErrorKind::ConnectionRefused => "connection refused".to_owned(),
                std::io::ErrorKind::ConnectionReset => "connection reset".to_owned(),
                _ => e.to_string(),
            };
            let hint = if target.defaulted {
                " (is PORT set? defaulted to 8080)"
            } else {
                ""
            };
            format!("mbr-probe: GET {url}: {what}{hint}")
        }
        Failure::Protocol(m) => format!("mbr-probe: GET {url}: {m}"),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let env_port = std::env::var("PORT").ok();
    let target = match resolve(&cli, env_port.as_deref()) {
        Ok(t) => t,
        Err(m) => {
            eprintln!("mbr-probe: {m}");
            return ExitCode::from(2);
        }
    };
    match get(&target, cli.timeout) {
        Ok((code, _)) if (200..300).contains(&code) => ExitCode::SUCCESS,
        Ok((code, reason)) => {
            eprintln!("mbr-probe: GET {} -> {code} {reason}", target.url());
            ExitCode::FAILURE
        }
        Err(f) => {
            eprintln!("{}", failure_message(&target, cli.timeout, &f));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(args: &[&str]) -> Cli {
        Cli::try_parse_from(std::iter::once("mbr-probe").chain(args.iter().copied())).unwrap()
    }

    #[test]
    fn status_line_parses() {
        assert_eq!(
            parse_status_line("HTTP/1.1 503 Service Unavailable\r\n"),
            Ok((503, "Service Unavailable"))
        );
        assert_eq!(parse_status_line("HTTP/1.0 200\r\n"), Ok((200, "")));
        assert!(parse_status_line("garbage").is_err());
        assert!(parse_status_line("HTTP/1.1 2000 OK").is_err());
        assert!(parse_status_line("SSH-2.0-OpenSSH").is_err());
    }

    #[test]
    fn url_wins_over_everything() {
        let t = resolve(
            &cli(&["live", "--url", "http://svc:9000/x", "--port", "1"]),
            Some("2"),
        )
        .unwrap();
        assert_eq!(
            (t.host.as_str(), t.port, t.path.as_str()),
            ("svc", 9000, "/x")
        );
        assert!(!t.defaulted);
    }

    #[test]
    fn port_flag_wins_over_env() {
        let t = resolve(&cli(&["ready", "--host", "h", "--port", "1"]), Some("2")).unwrap();
        assert_eq!(
            (t.host.as_str(), t.port, t.path.as_str()),
            ("h", 1, "/readyz")
        );
        assert!(!t.defaulted);
    }

    #[test]
    fn env_wins_over_default() {
        let t = resolve(&cli(&["live"]), Some("9090")).unwrap();
        assert_eq!((t.port, t.defaulted), (9090, false));
    }

    #[test]
    fn default_is_8080_and_flagged() {
        for env in [None, Some("")] {
            let t = resolve(&cli(&["live"]), env).unwrap();
            assert_eq!(
                (t.host.as_str(), t.port, t.defaulted),
                ("127.0.0.1", 8080, true)
            );
        }
    }

    #[test]
    fn bad_env_port_is_a_usage_error() {
        assert!(resolve(&cli(&["live"]), Some("http")).is_err());
    }

    #[test]
    fn url_forms() {
        let t = parse_url("http://[::1]:81").unwrap();
        assert_eq!((t.host.as_str(), t.port, t.path.as_str()), ("::1", 81, "/"));
        assert_eq!(t.url(), "http://[::1]:81/");
        let t = parse_url("http://example").unwrap();
        assert_eq!((t.port, t.path.as_str()), (80, "/"));
        assert!(
            parse_url("https://x")
                .unwrap_err()
                .contains("tls is not supported")
        );
        assert!(parse_url("ftp://x").is_err());
        assert!(parse_url("http://:80/").is_err());
        assert!(parse_url("http://h:port/").is_err());
    }

    #[test]
    fn refused_hint_only_when_defaulted() {
        let refused = || Failure::Io(std::io::ErrorKind::ConnectionRefused.into());
        let mut t = resolve(&cli(&["live"]), None).unwrap();
        let msg = failure_message(&t, Duration::from_secs(2), &refused());
        assert_eq!(
            msg,
            "mbr-probe: GET http://127.0.0.1:8080/healthz: connection refused (is PORT set? defaulted to 8080)"
        );
        t.defaulted = false;
        assert!(!failure_message(&t, Duration::from_secs(2), &refused()).contains("defaulted"));
        assert_eq!(
            failure_message(&t, Duration::from_millis(500), &Failure::Timeout),
            "mbr-probe: GET http://127.0.0.1:8080/healthz: timed out after 500ms"
        );
    }
}
