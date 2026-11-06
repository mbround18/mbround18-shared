//! Every row of `contracts/csrf.md`'s decision table, plus the `safe_return_path` pins.
#![allow(clippy::unwrap_used, clippy::missing_const_for_fn)]

use mbr_auth_core::csrf::{CsrfConfig, CsrfError, RequestParts, check_mutation, safe_return_path};
use url::Url;

const CSRF: &str = "tok";

fn cfg() -> CsrfConfig {
    CsrfConfig::from_public_origin(Url::parse("https://app.example").unwrap())
}

fn parts<'a>(
    origin: Option<&'a str>,
    sfs: Option<&'a str>,
    tok: Option<&'a str>,
) -> RequestParts<'a> {
    RequestParts {
        origin,
        sec_fetch_site: sfs,
        csrf_token: tok,
    }
}

#[test]
fn table() {
    let cfg = cfg();
    let ok = Ok(());
    let rows: Vec<(RequestParts<'_>, Result<(), CsrfError>)> = vec![
        // == public origin, no SFS / same-origin / none, no token
        (parts(Some("https://app.example"), None, None), ok),
        (
            parts(Some("https://app.example"), Some("same-origin"), None),
            ok,
        ),
        (parts(Some("https://app.example"), Some("none"), None), ok),
        // == public origin with matching token
        (parts(Some("https://app.example"), None, Some(CSRF)), ok),
        // == public origin with mismatching token
        (
            parts(
                Some("https://app.example"),
                Some("same-origin"),
                Some("nope"),
            ),
            Err(CsrfError::TokenMismatch),
        ),
        // == public origin but cross-site / same-site
        (
            parts(Some("https://app.example"), Some("cross-site"), Some(CSRF)),
            Err(CsrfError::CrossSite),
        ),
        (
            parts(Some("https://app.example"), Some("same-site"), None),
            Err(CsrfError::CrossSite),
        ),
        // != public origin
        (
            parts(Some("https://evil.example"), None, Some(CSRF)),
            Err(CsrfError::OriginMismatch),
        ),
        (
            parts(Some("null"), None, Some(CSRF)),
            Err(CsrfError::OriginMismatch),
        ),
        (
            parts(Some("http://app.example"), None, None),
            Err(CsrfError::OriginMismatch),
        ),
        (
            parts(Some("https://app.example:8443"), None, None),
            Err(CsrfError::OriginMismatch),
        ),
        // absent origin, cross-site
        (
            parts(None, Some("cross-site"), Some(CSRF)),
            Err(CsrfError::CrossSite),
        ),
        // absent origin, non-browser client with token
        (parts(None, None, Some(CSRF)), ok),
        (parts(None, Some("none"), Some(CSRF)), ok),
        // absent origin, no/mismatched token
        (parts(None, None, None), Err(CsrfError::MissingToken)),
        (
            parts(None, Some("same-origin"), Some("x")),
            Err(CsrfError::TokenMismatch),
        ),
    ];
    for (p, expected) in rows {
        assert_eq!(check_mutation(&p, CSRF, &cfg), expected, "{p:?}");
    }
}

#[test]
fn origin_comparison_normalises_case_and_default_port() {
    let cfg = cfg();
    assert_eq!(
        check_mutation(
            &parts(Some("HTTPS://App.Example:443"), None, None),
            CSRF,
            &cfg
        ),
        Ok(())
    );
}

#[test]
fn require_token_applies_to_same_origin() {
    let cfg = cfg().require_token(true);
    assert_eq!(
        check_mutation(&parts(Some("https://app.example"), None, None), CSRF, &cfg),
        Err(CsrfError::MissingToken)
    );
    assert_eq!(
        check_mutation(
            &parts(Some("https://app.example"), None, Some(CSRF)),
            CSRF,
            &cfg
        ),
        Ok(())
    );
}

#[test]
fn safe_return_path_pins() {
    for ok in ["/dash", "/a?b=c#d", "/"] {
        assert_eq!(safe_return_path(ok), ok, "{ok}");
    }
    for bad in [
        "//evil",
        "/\\evil",
        "https://evil",
        "javascript:alert(1)",
        "/%2F%2Fevil",
        "",
        "/a\r\nb",
        "/%2f%5cevil",
    ] {
        assert_eq!(safe_return_path(bad), "/", "{bad:?}");
    }
    let long = format!("/{}", "a".repeat(2048));
    assert_eq!(safe_return_path(&long), "/");
}

/// fathom `web-auth/src/csrf.rs::check_mutation(origin, sfs, session_csrf, header_csrf)`
/// row for row, with `require_token(true)` (fathom always requires the header). Two rows differ
/// on purpose and are recorded in `docs/guides/auth-migration.md`:
/// a missing `Origin` with a valid token is accepted (non-browser clients), and
/// `Sec-Fetch-Site: none` is accepted (a user-initiated navigation cannot carry the header).
#[test]
fn fathom_check_mutation_parity() {
    const O: &str = "https://app.example";
    let cfg = cfg().require_token(true);
    let rows: Vec<(RequestParts<'_>, bool, bool)> = vec![
        // (request, fathom verdict, ours)
        (parts(Some(O), Some("same-origin"), Some(CSRF)), true, true),
        (parts(Some(O), None, Some(CSRF)), true, true),
        (parts(Some(O), Some("cross-site"), Some(CSRF)), false, false),
        (parts(Some(O), Some("same-site"), Some(CSRF)), false, false),
        (
            parts(Some("https://app.example.evil"), None, Some(CSRF)),
            false,
            false,
        ),
        (
            parts(Some("http://app.example"), None, Some(CSRF)),
            false,
            false,
        ),
        (parts(Some("null"), None, Some(CSRF)), false, false),
        (parts(Some(O), None, Some("wrong")), false, false),
        (parts(Some(O), None, None), false, false),
        (parts(None, None, None), false, false),
        // deliberate differences
        (parts(None, None, Some(CSRF)), false, true),
        (parts(Some(O), Some("none"), Some(CSRF)), false, true),
    ];
    for (p, fathom, ours) in rows {
        assert_eq!(check_mutation(&p, CSRF, &cfg).is_ok(), ours, "{p:?}");
        if fathom != ours {
            eprintln!("documented difference: {p:?} fathom={fathom} ours={ours}");
        }
    }
}
