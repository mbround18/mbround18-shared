//! Private-network check for the collector endpoint (`<P>_OTEL_REQUIRE_PRIVATE`).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs as _};

use url::Host;

use crate::config::{Protocol, TelemetryConfig};
use crate::error::{Result, TelemetryError};

/// Hostname resolution seam; tests pass a fake map.
pub trait Resolver: Send + Sync {
    /// Every address `host:port` resolves to.
    ///
    /// # Errors
    /// Resolution failures, which `validate` reports as "could not resolve".
    fn resolve(&self, host: &str, port: u16) -> std::io::Result<Vec<IpAddr>>;
}

/// The system resolver (`ToSocketAddrs`).
#[derive(Debug, Clone, Copy, Default)]
pub struct StdResolver;

impl Resolver for StdResolver {
    fn resolve(&self, host: &str, port: u16) -> std::io::Result<Vec<IpAddr>> {
        Ok((host, port).to_socket_addrs()?.map(|a| a.ip()).collect())
    }
}

/// Loopback, RFC 1918, link-local, CGNAT (`100.64/10`), IPv6 loopback, unique-local and
/// link-local, and IPv4-mapped IPv6 forms of the above.
#[must_use]
pub fn is_private(addr: IpAddr) -> bool {
    match addr {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_v4(v4);
            }
            v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local()
        }
    }
}

fn is_private_v4(v4: Ipv4Addr) -> bool {
    let [a, b, _, _] = v4.octets();
    v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || (a == 100 && (64..=127).contains(&b))
}

const fn is_unspecified(addr: IpAddr) -> bool {
    match addr {
        IpAddr::V4(v4) => v4.is_unspecified(),
        IpAddr::V6(v6) => v6.is_unspecified(),
    }
}

/// Reject a config whose endpoint is public when `require_private_endpoint` is set.
pub(crate) fn check_endpoint(config: &TelemetryConfig, resolver: &dyn Resolver) -> Result<()> {
    if !config.require_private_endpoint {
        return Ok(());
    }
    let endpoints = [
        config.endpoint.as_ref(),
        config.signal_endpoints.traces.as_ref(),
        config.signal_endpoints.metrics.as_ref(),
        config.signal_endpoints.logs.as_ref(),
    ];
    for url in endpoints.into_iter().flatten() {
        let host_text = url.host_str().unwrap_or_default().to_owned();
        let addresses = match url.host() {
            Some(Host::Ipv4(v4)) => vec![IpAddr::V4(v4)],
            Some(Host::Ipv6(v6)) => vec![IpAddr::V6(v6)],
            Some(Host::Domain(domain)) => {
                let port = url
                    .port_or_known_default()
                    .unwrap_or(match config.protocol {
                        Protocol::Grpc => 4317,
                        Protocol::HttpProtobuf => 4318,
                    });
                resolver
                    .resolve(domain, port)
                    .map_err(|e| TelemetryError::PublicEndpoint {
                        host: host_text.clone(),
                        address: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
                        flag: format!("could not resolve: {e}; <P>_OTEL_REQUIRE_PRIVATE"),
                    })?
            }
            None => continue,
        };
        if let Some(public) = addresses
            .into_iter()
            .find(|a| !is_private(*a) && !is_unspecified(*a))
        {
            return Err(TelemetryError::PublicEndpoint {
                host: host_text,
                address: public,
                flag: "<P>_OTEL_REQUIRE_PRIVATE".to_owned(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap_or_else(|_| panic!("bad ip {s}"))
    }

    #[test]
    fn predicate_table() {
        for private in [
            "10.0.0.5",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "127.0.0.1",
            "127.1.2.3",
            "169.254.1.1",
            "100.64.0.1",
            "100.127.255.254",
            "::1",
            "fd00::1",
            "fc00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
            "::ffff:127.0.0.1",
            "::ffff:100.64.0.1",
        ] {
            assert!(is_private(ip(private)), "{private} should be private");
        }
        for public in [
            "8.8.8.8",
            "93.184.216.34",
            "172.32.0.1",
            "100.128.0.1",
            "100.63.255.255",
            "2001:db8::1",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
            "fec0::1",
        ] {
            assert!(!is_private(ip(public)), "{public} should be public");
        }
    }
}
