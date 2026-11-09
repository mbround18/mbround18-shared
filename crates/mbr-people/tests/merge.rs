//! T017: strong-key merge suggestions only, never on names; dismissed pairs stay dismissed;
//! `merge` keeps FR-202 values and records the alias.
#![allow(clippy::unwrap_used, missing_docs)]

use chrono::{DateTime, TimeZone, Utc};
use mbr_codes::{CodeId, read};
use mbr_people::{MergeReason, Person, PersonInput, Source, merge, suggest_merges};
use mbr_tenancy::{PersonId, TenantId};
use uuid::Uuid;

fn t(sec: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 8, 10, 0, sec).unwrap()
}

const T: TenantId = TenantId(Uuid::from_u128(9));

const fn pid(n: u128) -> PersonId {
    PersonId(Uuid::from_u128(n))
}

fn typed(n: u128, name: &str, email: Option<&str>, at: u32) -> Person {
    let input = PersonInput {
        name: Some(name.into()),
        email: email.map(Into::into),
        ..PersonInput::default()
    };
    Person::create(pid(n), T, input, None, t(at)).unwrap()
}

fn badge(n: u128, raw: &str, at: u32) -> Person {
    Person::create(
        pid(n),
        T,
        PersonInput::default(),
        Some((&read(raw), Some("sema2026"))),
        t(at),
    )
    .unwrap()
}

#[test]
fn suggests_on_strong_keys_only() {
    let people = vec![
        badge(1, "100$X$Ann$Lee$Acme", 0),
        badge(2, "100$Y$Ann$Lee$Acme Inc", 1),
        typed(3, "Bo Chen", Some("Bo@X.test"), 2),
        typed(4, "Bo Chen", Some(" bo@x.test"), 3),
        typed(5, "Ann Lee", None, 4),
    ];
    let s = suggest_merges(&people, &[]);
    assert_eq!(s.len(), 2, "{s:?}");
    assert_eq!((s[0].keep, s[0].other), (pid(1), pid(2)));
    assert_eq!(
        s[0].reason,
        MergeReason::SharedCode(CodeId::new("sema2026", "100"))
    );
    assert_eq!((s[1].keep, s[1].other), (pid(3), pid(4)));
    assert_eq!(s[1].reason, MergeReason::SharedEmail("bo@x.test".into()));
}

#[test]
fn dismissed_pairs_are_not_suggested_again() {
    let people = vec![
        typed(3, "Bo", Some("bo@x.test"), 0),
        typed(4, "Bo", Some("bo@x.test"), 1),
    ];
    assert_eq!(suggest_merges(&people, &[(pid(4), pid(3))]), Vec::new());
}

#[test]
fn merge_keeps_typed_and_earlier_values_and_records_alias() {
    let mut keep = badge(1, "100$X$Ann$Lee$Acme", 0);
    let mut other = typed(2, "Annie Lee", Some("ann@x.test"), 1);
    other.fill(
        &read("100$X$Ann$Lee$Other Co"),
        &Source::Read(mbr_codes::Format::Sema2026),
        t(2),
    );
    keep.add_code(CodeId::new("vcard", "a"));
    let merged = merge(keep, other, t(10)).unwrap();
    assert_eq!(merged.id, pid(1));
    assert_eq!(merged.name.as_ref().unwrap().value, "Annie Lee"); // typed beats read
    assert_eq!(merged.organization.as_ref().unwrap().value, "Acme"); // both read: earlier wins
    assert_eq!(merged.email.as_ref().unwrap().value, "ann@x.test"); // only one side had it
    assert_eq!(merged.aliases, vec![pid(2)]);
    assert_eq!(
        merged.code_ids,
        vec![CodeId::new("sema2026", "100"), CodeId::new("vcard", "a")]
    );
    assert_eq!((merged.created_at, merged.updated_at), (t(0), t(10)));
}

#[test]
fn merge_across_tenants_is_refused() {
    let a = typed(1, "A", None, 0);
    let mut b = typed(2, "B", None, 0);
    b.tenant = TenantId(Uuid::from_u128(77));
    assert!(merge(a, b, t(1)).is_err());
}
