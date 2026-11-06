//! T029: cookie attributes, loopback relaxation and `cookie_value`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use http::HeaderMap;
use http::header::COOKIE;
use mbr_auth_axum::{CookieConfig, SameSite, cookie_value};
use mbr_auth_core::AuthError;
use secrecy::SecretString;
use url::Url;

fn https() -> CookieConfig {
    CookieConfig::from_public_origin("session", &Url::parse("https://app.example").unwrap())
        .unwrap()
}

#[test]
fn https_origin_hardens_both_cookies() {
    let cfg = https();
    assert_eq!(cfg.session_cookie_name(), "__Host-session");
    assert_eq!(cfg.csrf_cookie_name(), "__Host-session-csrf");
    let session = cfg.set_session(&SecretString::from("tok"), Duration::from_secs(3600));
    assert_eq!(
        session.to_str().unwrap(),
        "__Host-session=tok; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=3600"
    );
    assert!(
        session.is_sensitive(),
        "session Set-Cookie must be sensitive"
    );
    let csrf = cfg.set_csrf("c1", Duration::from_secs(3600));
    assert_eq!(
        csrf.to_str().unwrap(),
        "__Host-session-csrf=c1; Path=/; Secure; SameSite=Strict; Max-Age=3600"
    );
}

#[test]
fn same_site_strict_is_honoured() {
    let cfg = https().same_site(SameSite::Strict);
    let v = cfg.set_session(&SecretString::from("tok"), Duration::from_secs(1));
    assert!(v.to_str().unwrap().contains("SameSite=Strict"));
}

#[test]
fn clears_use_empty_value_and_max_age_zero() {
    let cfg = https();
    assert_eq!(
        cfg.clear_session().to_str().unwrap(),
        "__Host-session=; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=0"
    );
    assert_eq!(
        cfg.clear_csrf().to_str().unwrap(),
        "__Host-session-csrf=; Path=/; Secure; SameSite=Strict; Max-Age=0"
    );
}

#[test]
fn http_loopback_drops_host_prefix_and_secure() {
    for origin in [
        "http://localhost:3000",
        "http://127.0.0.1:8080",
        "http://[::1]:3000",
    ] {
        let cfg = CookieConfig::from_public_origin("session", &Url::parse(origin).unwrap())
            .unwrap_or_else(|e| panic!("{origin}: {e}"));
        assert_eq!(cfg.session_cookie_name(), "session", "{origin}");
        assert_eq!(cfg.csrf_cookie_name(), "session-csrf", "{origin}");
        let v = cfg.set_session(&SecretString::from("tok"), Duration::from_secs(5));
        assert_eq!(
            v.to_str().unwrap(),
            "session=tok; Path=/; HttpOnly; SameSite=Lax; Max-Age=5",
            "{origin}"
        );
    }
}

#[test]
fn http_non_loopback_is_a_config_error() {
    let err =
        CookieConfig::from_public_origin("session", &Url::parse("http://example.com").unwrap())
            .expect_err("must reject");
    assert!(matches!(err, AuthError::Config(_)), "{err:?}");
    let err =
        CookieConfig::from_public_origin("session", &Url::parse("ftp://app.example").unwrap())
            .expect_err("must reject");
    assert!(matches!(err, AuthError::Config(_)), "{err:?}");
}

#[test]
fn cookie_names_are_validated() {
    let origin = Url::parse("https://app.example").unwrap();
    for bad in ["", "a b", "a;b", "a=b"] {
        assert!(
            CookieConfig::from_public_origin(bad, &origin).is_err(),
            "{bad:?} must be rejected"
        );
    }
    let fathom = CookieConfig::from_public_origin("fathom_session", &origin).unwrap();
    assert_eq!(fathom.session_cookie_name(), "__Host-fathom_session");
    assert_eq!(fathom.csrf_cookie_name(), "__Host-fathom_session-csrf");
}

#[test]
fn cookie_value_searches_every_cookie_header() {
    let mut headers = HeaderMap::new();
    headers.append(COOKIE, "a=1; b=2".parse().unwrap());
    headers.append(COOKIE, " __Host-session=tok ;c=3".parse().unwrap());
    assert_eq!(cookie_value(&headers, "a"), Some("1"));
    assert_eq!(cookie_value(&headers, "b"), Some("2"));
    assert_eq!(cookie_value(&headers, "__Host-session"), Some("tok"));
    assert_eq!(cookie_value(&headers, "c"), Some("3"));
    assert_eq!(cookie_value(&headers, "session"), None);
    assert_eq!(cookie_value(&HeaderMap::new(), "a"), None);
}

#[test]
fn cookie_value_takes_the_first_match_and_does_not_decode() {
    let mut headers = HeaderMap::new();
    headers.append(COOKIE, "x=first%20; x=second".parse().unwrap());
    assert_eq!(cookie_value(&headers, "x"), Some("first%20"));
}

/// T080: fathom keeps its cookie names through the migration.
#[test]
fn fathom_session_cookie_names_are_preserved() {
    let cfg = CookieConfig::from_public_origin(
        "fathom_session",
        &Url::parse("https://fathom.example.com").unwrap(),
    )
    .unwrap();
    assert_eq!(cfg.session_cookie_name(), "__Host-fathom_session");
    assert_eq!(cfg.csrf_cookie_name(), "__Host-fathom_session-csrf");
    let mut headers = HeaderMap::new();
    headers.insert(
        COOKIE,
        "a=1; __Host-fathom_session=abc; x-__Host-fathom_session=evil"
            .parse()
            .unwrap(),
    );
    assert_eq!(
        cookie_value(&headers, &cfg.session_cookie_name()),
        Some("abc"),
        "exact-name match, as fathom's cookie_value"
    );
}
