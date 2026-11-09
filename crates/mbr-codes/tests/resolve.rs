//! T013: `MemResolver`.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_codes::{CodeId, CodeResolver, Format, MemResolver, Reading};

#[tokio::test]
async fn resolves_known_codes_only() {
    let r = MemResolver::default().with(
        CodeId::new("sema2026", "299987"),
        Reading {
            email: Some(" m@example.com ".into()),
            ..Reading::empty(Format::Sema2026)
        },
    );
    let got = r
        .resolve(&CodeId::new("sema2026", "299987"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.email.as_deref(), Some("m@example.com"));
    assert_eq!(
        r.resolve(&CodeId::new("sema2026", "1")).await.unwrap(),
        None
    );
}
