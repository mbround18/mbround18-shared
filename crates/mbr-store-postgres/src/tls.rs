//! TLS rule (research R4): non-loopback hosts must use `sslmode=require` or stronger unless the
//! adopter opts into plaintext at runtime.

use std::net::IpAddr;
use std::str::FromStr as _;

use mbr_store_core::{Result, StoreError};
use sqlx::postgres::{PgConnectOptions, PgSslMode};

/// Parse `url` and apply the TLS rule. A URL without `sslmode` is upgraded to `Require`; an
/// explicit `disable`/`allow`/`prefer` on a non-loopback host is rejected unless
/// `danger_plaintext`. Loopback hosts are left untouched.
///
/// # Errors
/// `Config("invalid database url")` when the URL does not parse (the text is never echoed);
/// `Config("TLS required for <host>; …")` on a plaintext downgrade.
pub(crate) fn harden(url: &str, danger_plaintext: bool) -> Result<PgConnectOptions> {
    let opts = PgConnectOptions::from_str(url)
        .map_err(|_| StoreError::Config("invalid database url".into()))?;
    let explicit = url::Url::parse(url).is_ok_and(|u| u.query_pairs().any(|(k, _)| k == "sslmode"));
    let host = opts.get_host().to_owned();
    if is_loopback(&host) || danger_plaintext {
        return Ok(opts);
    }
    match opts.get_ssl_mode() {
        PgSslMode::Require | PgSslMode::VerifyCa | PgSslMode::VerifyFull => Ok(opts),
        _ if !explicit => Ok(opts.ssl_mode(PgSslMode::Require)),
        _ => Err(StoreError::Config(format!(
            "TLS required for {host}; set sslmode=require or opt in with danger_plaintext"
        ))),
    }
}

pub(crate) fn is_loopback(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOSTS_LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];
    const MODES_WEAK: [&str; 3] = ["disable", "allow", "prefer"];
    const MODES_STRONG: [&str; 3] = ["require", "verify-ca", "verify-full"];

    fn url(host: &str, mode: Option<&str>) -> String {
        let q = mode.map(|m| format!("?sslmode={m}")).unwrap_or_default();
        format!("postgres://u:p@{host}:5432/db{q}")
    }

    #[test]
    fn loopback_hosts_accept_everything() {
        for host in HOSTS_LOOPBACK {
            for mode in MODES_WEAK.iter().chain(&MODES_STRONG) {
                assert!(
                    harden(&url(host, Some(mode)), false).is_ok(),
                    "{host} {mode}"
                );
            }
            assert!(harden(&url(host, None), false).is_ok(), "{host}");
        }
    }

    #[test]
    fn remote_without_sslmode_is_upgraded_to_require() {
        let opts = harden(&url("db.internal", None), false).unwrap();
        assert!(matches!(opts.get_ssl_mode(), PgSslMode::Require));
    }

    #[test]
    fn remote_weak_modes_are_rejected_without_opt_in() {
        for mode in MODES_WEAK {
            let err = harden(&url("db.internal", Some(mode)), false).unwrap_err();
            let text = err.to_string();
            assert!(text.contains("db.internal"), "{text}");
            assert!(!text.contains("u:p@"), "{text}");
            assert!(matches!(err, StoreError::Config(_)));
        }
    }

    #[test]
    fn remote_weak_modes_pass_with_danger_plaintext() {
        for mode in MODES_WEAK {
            let opts = harden(&url("db.internal", Some(mode)), true).unwrap();
            assert!(!matches!(opts.get_ssl_mode(), PgSslMode::Require));
        }
    }

    #[test]
    fn remote_strong_modes_pass_through() {
        for mode in MODES_STRONG {
            assert!(harden(&url("db.internal", Some(mode)), false).is_ok());
        }
    }

    #[test]
    fn unparsable_url_is_config_without_text() {
        let err = harden("not a url ::: secret-password", false).unwrap_err();
        assert_eq!(err.to_string(), "store configuration: invalid database url");
    }
}
