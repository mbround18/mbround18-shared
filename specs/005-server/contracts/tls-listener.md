# Contract: `TlsListener`, PROXY protocol v2 and `RedirectListener` (feature `tls`)

## Construction
```rust
let cfg = TlsAcceptorConfig::from_config(&tls_config)?;          // mbr_config::TlsConfig { cert, key, redirect_port, proxy_protocol_trusted }
let listener = TlsListener::bind(addr, cfg).await?;
mbr_server::serve(listener, router, mbr_server::shutdown_signal()).await?;
if let Some(port) = tls_config.redirect_port {
    tokio::spawn(RedirectListener::bind((addr.ip(), port).into()).await?.serve(shutdown_signal()));
}
```
`install_crypto_provider()` is called inside `TlsAcceptorConfig::build`, `serve`, and `spawn` — adopters never call rustls directly.

## TLS parameters (not configurable below the stated line)
| Parameter | Value | Configurable |
|---|---|---|
| Protocol versions | TLS 1.3 only | no |
| Crypto provider | `rustls::crypto::ring` | no |
| Cipher suites | ring TLS 1.3 defaults (AES-256-GCM, AES-128-GCM, CHACHA20-POLY1305) | no |
| Client auth | none | no (mTLS is out of scope) |
| ALPN | `h2`, `http/1.1` (in that order) | `.alpn(..)` |
| 0-RTT early data | disabled | no |
| Handshake timeout | 10 s (covers PROXY header read + handshake) | `.handshake_timeout` |
| Concurrent handshakes | 1024 permits; excess connections queue | `.max_concurrent_handshakes` |
| Certificate formats | PEM chain (`CERTIFICATE` blocks); key PKCS#8, PKCS#1 (RSA), SEC1 (EC) | — |
| Reload | none (restart to rotate; documented) | — |

Observed behaviour: a TLS 1.2-only client fails the handshake with `protocol_version` alert; the server logs `debug!(peer, error, "tls handshake failed")` and the accept loop continues. Handshake failures never reach `serve` as errors.

## PROXY protocol
| Condition | Behaviour |
|---|---|
| `proxy_protocol_trusted` empty | PROXY parsing disabled; first bytes go straight to TLS |
| non-empty, TCP peer not in any CIDR | connection closed before any read; `debug!(peer, "untrusted proxy peer")` |
| non-empty, trusted peer, valid v2 `PROXY` header | `ConnectInfo` = header source address; surplus bytes fed to TLS |
| non-empty, trusted peer, v2 `LOCAL` command | `ConnectInfo` = TCP peer (health-check connections from the LB) |
| v1 text signature `PROXY ` | closed; `ProxyError::V1NotSupported` |
| bad signature / unsupported family (UNIX, DGRAM) / length > 65535 | closed; `debug!` with `ProxyError` code |
| header incomplete within handshake timeout | closed |

`parse_v2(&[u8]) -> Result<Parsed, ProxyError>` is public for tests: `Complete { header, consumed }` or `Incomplete { need }` (minimum 16 bytes before the length is known).

## `RedirectListener`
| Request | Response |
|---|---|
| any method, `Host: example.com`, `/a/b?x=1` | `308 Permanent Redirect`, `Location: https://example.com/a/b?x=1`, empty body, `Cache-Control: no-store` |
| `Host` with port (`example.com:8080`) | port dropped: `Location: https://example.com/a/b?x=1` (TLS port assumed default; `redirect_target_port(u16)` builder adds one) |
| missing or invalid `Host` | `400 Bad Request`, `text/plain` body `missing host` |
| `/healthz`, `/readyz` | 308 like any other path (probes are expected to hit the TLS port) |

## Test obligations (`crates/mbr-server/tests/`, all with `rcgen` localhost cert)
1. `tls_listener.rs`: `reqwest` with a trust root for the generated cert gets 200 over TLS 1.3; `.max_tls_version(TLS_1_2)` fails; `http2_prior_knowledge()` succeeds (ALPN h2).
2. `tls_listener.rs`: client connects and never writes → dropped after handshake timeout (paused clock); subsequent connection succeeds.
3. `tls_listener.rs`: `max_concurrent_handshakes(1)` with one stalled client → second client completes only after the first is dropped (queue, not reject).
4. `proxy_v2.rs` (unit): byte vectors for IPv4/IPv6 PROXY, LOCAL, TLV-carrying header, v1 text, bad signature, truncated (Incomplete need), oversize.
5. `proxy_v2.rs` (integration): trusted `127.0.0.0/8` + v2 header → `ConnectInfo` equals header source; untrusted CIDR → connection closed; trusted peer with no header → closed.
6. `redirect.rs`: table above as `oneshot` cases.
7. `no_tls_feature.rs` is replaced by a CI step: `cargo tree -p mbr-server -e normal --no-default-features --features health,telemetry | grep -c rustls` must print 0.
