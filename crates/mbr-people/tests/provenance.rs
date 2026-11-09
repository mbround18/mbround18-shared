//! T016: typed beats read at creation; machines fill gaps; caps reject, never truncate.
#![allow(clippy::unwrap_used, missing_docs)]

use chrono::{DateTime, TimeZone, Utc};
use mbr_codes::{CodeId, Format, Reading, read};
use mbr_people::{Person, PersonInput, Source};
use mbr_tenancy::{PersonId, TenantId};
use uuid::Uuid;

fn t(sec: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 8, 10, 0, sec).unwrap()
}

const fn ids() -> (PersonId, TenantId) {
    (PersonId(Uuid::from_u128(1)), TenantId(Uuid::from_u128(9)))
}

#[test]
fn typed_beats_read_at_creation() {
    let (id, tenant) = ids();
    let reading = read("299987$AAIW1126$Michael$Bruno$Acme");
    let typed = PersonInput {
        name: Some("Mike Bruno".into()),
        ..PersonInput::default()
    };
    let p = Person::create(id, tenant, typed, Some((&reading, Some("sema2026"))), t(0)).unwrap();
    let name = p.name.as_ref().unwrap();
    assert_eq!(name.value, "Mike Bruno");
    assert_eq!(name.source, Source::Typed);
    let org = p.organization.as_ref().unwrap();
    assert_eq!(
        (org.value.as_str(), &org.source),
        ("Acme", &Source::Read(Format::Sema2026))
    );
    assert_eq!(p.code_ids, vec![CodeId::new("sema2026", "299987")]);
}

#[test]
fn resolver_fills_empty_fields_only() {
    let (id, tenant) = ids();
    let typed = PersonInput {
        email: Some("me@typed.test".into()),
        ..PersonInput::default()
    };
    let mut p = Person::create(id, tenant, typed, None, t(0)).unwrap();
    let resolved = Reading {
        email: Some("other@issuer.test".into()),
        phone: Some("+1 555 0100".into()),
        ..Reading::empty(Format::Unknown)
    };
    assert!(p.fill(&resolved, &Source::Resolved("sema2026".into()), t(5)));
    assert_eq!(p.email.as_ref().unwrap().value, "me@typed.test");
    let phone = p.phone.as_ref().unwrap();
    assert_eq!((phone.value.as_str(), phone.set_at), ("+1 555 0100", t(5)));
    assert_eq!(p.updated_at, t(5));
    // Nothing left to fill: no change, no timestamp bump.
    assert!(!p.fill(&resolved, &Source::Resolved("sema2026".into()), t(9)));
    assert_eq!(p.updated_at, t(5));
}

#[test]
fn typed_edit_overwrites_and_blank_clears() {
    let (id, tenant) = ids();
    let mut p = Person::create(
        id,
        tenant,
        PersonInput::default(),
        Some((&read("1$X$A$B$Acme"), None)),
        t(0),
    )
    .unwrap();
    assert_eq!(p.code_ids, Vec::new());
    let edit = PersonInput {
        organization: Some("Acme Corp".into()),
        name: Some("   ".into()),
        ..PersonInput::default()
    };
    p.apply_typed(edit, t(3)).unwrap();
    assert_eq!(p.organization.as_ref().unwrap().source, Source::Typed);
    assert_eq!(p.name, None);
}

#[test]
fn caps_reject_not_truncate() {
    let (id, tenant) = ids();
    for (field, input) in [
        (
            "name",
            PersonInput {
                name: Some("x".repeat(201)),
                ..PersonInput::default()
            },
        ),
        (
            "organization",
            PersonInput {
                organization: Some("x".repeat(201)),
                ..PersonInput::default()
            },
        ),
        (
            "email",
            PersonInput {
                email: Some("x".repeat(201)),
                ..PersonInput::default()
            },
        ),
        (
            "phone",
            PersonInput {
                phone: Some("1".repeat(61)),
                ..PersonInput::default()
            },
        ),
    ] {
        let err = Person::create(id, tenant, input, None, t(0)).unwrap_err();
        assert!(err.to_string().starts_with(field), "{err}");
    }
    let ok = PersonInput {
        name: Some("x".repeat(200)),
        phone: Some("1".repeat(60)),
        ..PersonInput::default()
    };
    assert!(Person::create(id, tenant, ok, None, t(0)).is_ok());
    // A failed edit changes nothing.
    let mut p = Person::create(
        id,
        tenant,
        PersonInput {
            name: Some("Ann".into()),
            ..PersonInput::default()
        },
        None,
        t(0),
    )
    .unwrap();
    let bad = PersonInput {
        name: Some("Bea".into()),
        phone: Some("1".repeat(61)),
        ..PersonInput::default()
    };
    assert!(p.apply_typed(bad, t(1)).is_err());
    assert_eq!(p.name.as_ref().unwrap().value, "Ann");
}

#[test]
fn whitespace_only_is_absent_and_strong_email_normalises() {
    let (id, tenant) = ids();
    let input = PersonInput {
        name: Some(" \t ".into()),
        email: Some("  Ann@Example.COM ".into()),
        ..PersonInput::default()
    };
    let p = Person::create(id, tenant, input, None, t(0)).unwrap();
    assert_eq!(p.name, None);
    assert_eq!(p.strong_email().as_deref(), Some("ann@example.com"));
}
