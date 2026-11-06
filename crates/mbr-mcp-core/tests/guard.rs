//! Contract `formatting.md` "Guard messages", and the annotation presets.
#![allow(clippy::unwrap_used)]

use mbr_mcp_core::guard::{DEFAULT_CONFIRM_HINT, ReadOnly, annotations, require_confirm};

#[test]
fn read_only_refuses_with_the_verb() {
    let err = ReadOnly(true).ensure_writable("compose down").unwrap_err();
    assert_eq!(
        err.to_string(),
        "refused: compose down is not allowed in read-only mode"
    );
    assert!(ReadOnly(false).ensure_writable("compose down").is_ok());
}

#[test]
fn confirm_refuses_with_effect_and_hint() {
    let err = require_confirm(
        false,
        "prune",
        "deletes every unused image",
        DEFAULT_CONFIRM_HINT,
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "refused: prune deletes every unused image; pass confirm: true to proceed"
    );
    assert!(
        require_confirm(
            true,
            "prune",
            "deletes every unused image",
            DEFAULT_CONFIRM_HINT
        )
        .is_ok()
    );
}

#[test]
fn annotation_presets() {
    assert_eq!(annotations::destructive().destructive_hint, Some(true));
    assert_eq!(annotations::read_only().read_only_hint, Some(true));
    assert_eq!(annotations::idempotent().idempotent_hint, Some(true));
}
