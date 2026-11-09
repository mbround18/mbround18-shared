//! T004: reference rules and serde shapes.
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_tenancy::{ContextRef, SubjectRef, TenantId};

#[test]
fn kinds_and_ids_are_checked() {
    assert!(ContextRef::new("gathering", "x").is_ok());
    assert!(ContextRef::new("my_scope2", "x").is_ok());
    for bad in ["", "Gathering", "2x", "a-b", &"a".repeat(33)] {
        assert!(ContextRef::new(bad, "x").is_err(), "{bad}");
    }
    assert!(SubjectRef::new("person", "").is_err());
    assert!(SubjectRef::new("person", " x").is_err());
    assert!(SubjectRef::new("person", "x".repeat(201)).is_err());
    assert!(SubjectRef::new("person", "x".repeat(200)).is_ok());
}

#[test]
fn serde_shapes() {
    let t: TenantId = "0190c3a0-0000-7000-8000-000000000001".parse().unwrap();
    assert_eq!(
        serde_json::to_string(&t).unwrap(),
        "\"0190c3a0-0000-7000-8000-000000000001\""
    );
    let c = ContextRef::new("place", "lobby").unwrap();
    let json = serde_json::to_value(&c).unwrap();
    assert_eq!(json, serde_json::json!({ "kind": "place", "id": "lobby" }));
    assert_eq!(serde_json::from_value::<ContextRef>(json).unwrap(), c);
    assert!("nope".parse::<TenantId>().is_err());
}
