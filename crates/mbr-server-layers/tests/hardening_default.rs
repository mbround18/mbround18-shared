//! `Hardening::new().apply(router)` compiles and answers with the contract's default headers.
mod common;

use http::StatusCode;
use mbr_server_layers::Hardening;

#[tokio::test]
async fn default_stack_serves_and_sets_headers() {
    let app = Hardening::new().apply(common::app());
    let (status, headers, body) = common::get_raw(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "ok");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(headers["x-frame-options"], "DENY");
    assert_eq!(
        headers["content-security-policy"],
        "default-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'"
    );
    assert!(
        !headers.contains_key("strict-transport-security"),
        "HSTS is opt-in"
    );
    let id = headers["x-request-id"].to_str().unwrap_or_default();
    assert_eq!(id.len(), 32);
    assert!(
        id.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
}

#[tokio::test]
async fn from_lookup_reads_every_key() {
    let env: std::collections::HashMap<String, String> = [
        ("BODY_LIMIT_BYTES", "10"),
        ("CONCURRENCY_LIMIT", "2"),
        ("REQUEST_TIMEOUT_SECS", "0"),
        ("REQUEST_TIMEOUT_STATUS", "504"),
        ("HSTS", "true"),
        (
            "CORS_ALLOWED_ORIGINS",
            "https://a.example, https://b.example:8443",
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let h = Hardening::from_lookup(&env).unwrap_or_else(|e| panic!("{e}"));
    let dbg = format!("{h:?}");
    assert!(dbg.contains("body_limit: Some(10)"), "{dbg}");
    assert!(dbg.contains("concurrency_limit: 2"), "{dbg}");
    assert!(dbg.contains("timeout: None"), "{dbg}");
    assert!(dbg.contains("timeout_status: 504"), "{dbg}");
    let app = h.apply(common::app());
    let (_, headers, _) = common::get_raw(&app, "/").await;
    assert_eq!(
        headers["strict-transport-security"],
        "max-age=63072000; includeSubDomains"
    );
}

#[test]
fn from_lookup_rejects_bad_values() {
    use mbr_server_layers::HardeningError;
    let one = |k: &str, v: &str| {
        let env: std::collections::HashMap<String, String> =
            std::iter::once((k.to_owned(), v.to_owned())).collect();
        Hardening::from_lookup(&env).err()
    };
    assert!(matches!(
        one("BODY_LIMIT_BYTES", "lots"),
        Some(HardeningError::InvalidEnv {
            name: "BODY_LIMIT_BYTES",
            ..
        })
    ));
    assert!(matches!(
        one("CONCURRENCY_LIMIT", "0"),
        Some(HardeningError::InvalidEnv { .. })
    ));
    assert!(matches!(
        one("REQUEST_TIMEOUT_STATUS", "500"),
        Some(HardeningError::InvalidTimeoutStatus { status: 500 })
    ));
    assert!(matches!(
        one("HSTS", "maybe"),
        Some(HardeningError::InvalidEnv { name: "HSTS", .. })
    ));
    assert!(matches!(
        one("CORS_ALLOWED_ORIGINS", "*"),
        Some(HardeningError::WildcardWithCredentials)
    ));
    assert!(matches!(
        one("CORS_ALLOWED_ORIGINS", "example.com"),
        Some(HardeningError::InvalidOrigin { .. })
    ));
    #[cfg(feature = "rate-limit")]
    assert!(matches!(
        one("RATE_LIMIT_RPS", "5"),
        Some(HardeningError::InvalidEnv {
            name: "RATE_LIMIT_BURST",
            ..
        })
    ));
}
