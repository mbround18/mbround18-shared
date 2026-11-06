//! PROXY protocol v2 (`HAProxy`, AWS NLB, GCP/Azure load balancers): binary header parsing.
//!
//! Only the binary v2 header is accepted. The human-readable v1 form is detected and refused so a
//! misconfigured balancer fails with a clear error rather than a TLS alert.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use tokio::io::{AsyncRead, AsyncReadExt as _};

/// The 12-byte v2 signature every header starts with.
const SIGNATURE: &[u8; 12] = b"\r\n\r\n\0\r\nQUIT\n";
/// Fixed part: signature, version/command, family/protocol, address length.
const FIXED: usize = 16;
/// Longest header (fixed part plus addresses and TLVs) this parser accepts.
///
/// Real balancers send well under 1 KiB; the cap bounds what an untrusted-but-allowlisted peer
/// can make the listener buffer before the TLS handshake starts.
pub const MAX_HEADER_LEN: usize = 16 * 1024;

/// What a complete v2 header said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyHeader {
    /// A proxied connection: `src` is the real client, `dst` the balancer's listening address.
    Proxy {
        /// Original client address.
        src: SocketAddr,
        /// Address the client connected to.
        dst: SocketAddr,
    },
    /// The balancer's own connection (health check); the TCP peer is the client.
    Local,
}

/// Result of parsing a buffer that may hold a partial header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parsed {
    /// A complete header occupying the first `consumed` bytes.
    Complete {
        /// What it said.
        header: ProxyHeader,
        /// Bytes of the buffer the header occupied.
        consumed: usize,
    },
    /// Not enough bytes yet: `need` is the total buffer length required to make progress.
    Incomplete {
        /// Total bytes needed (not the delta).
        need: usize,
    },
}

/// Why a header was rejected. The connection is closed in every case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ProxyError {
    /// The bytes do not start with the v2 signature.
    #[error("not a PROXY protocol v2 header")]
    BadSignature,
    /// A v1 (`PROXY TCP4 ...`) header; configure the balancer for v2.
    #[error("PROXY protocol v1 is not supported; use v2")]
    V1NotSupported,
    /// Version nibble other than 2.
    #[error("unsupported PROXY protocol version {0}")]
    BadVersion(u8),
    /// Command nibble other than LOCAL (0) or PROXY (1).
    #[error("unsupported PROXY protocol command {0}")]
    BadCommand(u8),
    /// Address family/transport this listener does not accept (UNIX sockets, datagrams).
    #[error("unsupported PROXY protocol family {family} / protocol {protocol}")]
    Unsupported {
        /// Address family nibble (1 inet, 2 inet6, 3 unix).
        family: u8,
        /// Transport protocol nibble (1 stream, 2 datagram).
        protocol: u8,
    },
    /// The address block is shorter than the family requires.
    #[error("PROXY protocol address block of {len} bytes is too short for family {family}")]
    BadLength {
        /// Address family nibble.
        family: u8,
        /// Declared address block length.
        len: usize,
    },
    /// Header longer than [`MAX_HEADER_LEN`].
    #[error("PROXY protocol header of {0} bytes exceeds the limit")]
    TooLong(usize),
}

impl ProxyError {
    /// Stable `snake_case` code for logs.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::BadSignature => "proxy_bad_signature",
            Self::V1NotSupported => "proxy_v1_not_supported",
            Self::BadVersion(_) => "proxy_bad_version",
            Self::BadCommand(_) => "proxy_bad_command",
            Self::Unsupported { .. } => "proxy_unsupported",
            Self::BadLength { .. } => "proxy_bad_length",
            Self::TooLong(_) => "proxy_too_long",
        }
    }
}

impl From<ProxyError> for io::Error {
    fn from(err: ProxyError) -> Self {
        Self::new(io::ErrorKind::InvalidData, err)
    }
}

/// Parse the start of a connection as a PROXY protocol v2 header.
///
/// Pure and incremental: call again with more bytes when it returns [`Parsed::Incomplete`].
/// Type-length-value extensions after the addresses are skipped, not interpreted.
///
/// # Errors
/// See [`ProxyError`]; every variant means the connection must be closed.
pub fn parse_v2(buf: &[u8]) -> Result<Parsed, ProxyError> {
    let head = buf.len().min(SIGNATURE.len());
    if buf[..head] != SIGNATURE[..head] {
        let v1 = b"PROXY ";
        let probe = buf.len().min(v1.len());
        return Err(if buf[..probe] == v1[..probe] {
            ProxyError::V1NotSupported
        } else {
            ProxyError::BadSignature
        });
    }
    if buf.len() < FIXED {
        return Ok(Parsed::Incomplete { need: FIXED });
    }
    let version = buf[12] >> 4;
    if version != 2 {
        return Err(ProxyError::BadVersion(version));
    }
    let command = buf[12] & 0x0f;
    if command > 1 {
        return Err(ProxyError::BadCommand(command));
    }
    let family = buf[13] >> 4;
    let protocol = buf[13] & 0x0f;
    let len = usize::from(u16::from_be_bytes([buf[14], buf[15]]));
    let total = FIXED + len;
    if total > MAX_HEADER_LEN {
        return Err(ProxyError::TooLong(total));
    }
    if buf.len() < total {
        return Ok(Parsed::Incomplete { need: total });
    }
    let complete = |header| {
        Ok(Parsed::Complete {
            header,
            consumed: total,
        })
    };
    // LOCAL, or PROXY with unspecified addresses: the TCP peer is the client.
    if command == 0 || family == 0 || protocol == 0 {
        return complete(ProxyHeader::Local);
    }
    let block = &buf[FIXED..total];
    let (src, dst) = match (family, protocol) {
        (1, 1) => {
            let Some(b) = block.get(..12) else {
                return Err(ProxyError::BadLength { family, len });
            };
            let ip = |o: &[u8]| IpAddr::V4(Ipv4Addr::new(o[0], o[1], o[2], o[3]));
            (
                SocketAddr::new(ip(&b[0..4]), u16::from_be_bytes([b[8], b[9]])),
                SocketAddr::new(ip(&b[4..8]), u16::from_be_bytes([b[10], b[11]])),
            )
        }
        (2, 1) => {
            let Some(b) = block.get(..36) else {
                return Err(ProxyError::BadLength { family, len });
            };
            let ip = |o: &[u8]| {
                let mut octets = [0u8; 16];
                octets.copy_from_slice(o);
                IpAddr::V6(Ipv6Addr::from(octets))
            };
            (
                SocketAddr::new(ip(&b[0..16]), u16::from_be_bytes([b[32], b[33]])),
                SocketAddr::new(ip(&b[16..32]), u16::from_be_bytes([b[34], b[35]])),
            )
        }
        _ => return Err(ProxyError::Unsupported { family, protocol }),
    };
    complete(ProxyHeader::Proxy { src, dst })
}

/// Read exactly one v2 header from `io`, leaving the stream positioned at the first byte after
/// it (no over-read, so the TLS `ClientHello` is untouched).
pub(crate) async fn read_header<S: AsyncRead + Unpin>(io: &mut S) -> io::Result<ProxyHeader> {
    let mut buf = Vec::with_capacity(FIXED + 36);
    loop {
        match parse_v2(&buf)? {
            Parsed::Complete { header, .. } => return Ok(header),
            Parsed::Incomplete { need } => {
                let have = buf.len();
                buf.resize(need, 0);
                io.read_exact(&mut buf[have..]).await?;
            }
        }
    }
}
