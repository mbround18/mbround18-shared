//! RFC 7636 Appendix B test vector.

use mbr_auth_core::pkce::{METHOD, Verifier};
use mbr_testkit::FakeRandom;

#[test]
fn rfc7636_appendix_b() {
    let v = Verifier::from_raw("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
    assert_eq!(
        v.challenge().as_str(),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    assert_eq!(METHOD, "S256");
}

#[test]
fn fresh_verifier_is_43_chars_and_redacted() {
    let v = Verifier::new(&FakeRandom::from_seed(3));
    assert_eq!(v.expose().len(), 43);
    assert_eq!(format!("{v:?}"), "Verifier([REDACTED])");
    assert_eq!(v.challenge().as_str().len(), 43);
}
