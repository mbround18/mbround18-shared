//! T023: what an encounter must hold (FR-301, FR-302), clamping (FR-304) and the 014
//! idempotency key (FR-305).
#![allow(clippy::unwrap_used, missing_docs)]

use chrono::{DateTime, Duration, TimeZone, Utc};
use mbr_codes::{Format, ReadPolicy};
use mbr_encounters::{EncounterKey, EncountersError, NewEncounter, RAW_MAX, clamp, key, prepare};
use mbr_tenancy::{ContextRef, EncounterId, MemberId, TenantId};
use uuid::Uuid;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 3, 14, 15, 0, 0).unwrap()
}

fn ctx() -> ContextRef {
    ContextRef::new("gathering", "g-1").unwrap()
}

const fn tenant() -> TenantId {
    TenantId(Uuid::from_u128(7))
}

fn typed(name: Option<&str>, org: Option<&str>) -> NewEncounter {
    NewEncounter {
        name: name.map(Into::into),
        organization: org.map(Into::into),
        ..NewEncounter::new(ctx(), now())
    }
}

fn invalid(r: Result<(), EncountersError>, field: &str) {
    match r {
        Err(EncountersError::Invalid { field: f, .. }) => assert_eq!(f, field),
        other => panic!("expected Invalid({field}), got {other:?}"),
    }
}

#[test]
fn needs_raw_or_a_name_or_an_organisation() {
    invalid(typed(None, None).validate(), "encounter");
    invalid(typed(Some("  \t "), Some(" ")).validate(), "encounter");
    assert!(typed(Some("Ada"), None).validate().is_ok());
    assert!(typed(None, Some("Acme")).validate().is_ok());
    let blank_raw = NewEncounter {
        raw: Some("   ".into()),
        ..NewEncounter::new(ctx(), now())
    };
    invalid(blank_raw.validate(), "encounter");
    let raw = NewEncounter {
        raw: Some("299987$AAIW1126$Ada$Lovelace$Acme".into()),
        ..NewEncounter::new(ctx(), now())
    };
    assert!(raw.validate().is_ok());
}

#[test]
fn caps_reject_never_truncate() {
    let at = |n: usize| NewEncounter {
        raw: Some("x".repeat(n)),
        ..NewEncounter::new(ctx(), now())
    };
    assert!(at(RAW_MAX).validate().is_ok());
    invalid(at(RAW_MAX + 1).validate(), "raw");
    // surrounding whitespace does not count
    let padded = NewEncounter {
        raw: Some(format!("  {}\n", "x".repeat(RAW_MAX))),
        ..NewEncounter::new(ctx(), now())
    };
    assert!(padded.validate().is_ok());
    invalid(typed(Some(&"n".repeat(201)), None).validate(), "name");
    invalid(
        typed(None, Some(&"o".repeat(201))).validate(),
        "organization",
    );
}

#[test]
fn bad_context_is_rejected() {
    let e = NewEncounter {
        context: ContextRef {
            kind: "Bad Kind".into(),
            id: "x".into(),
        },
        ..typed(Some("Ada"), None)
    };
    invalid(e.validate(), "context");
}

#[test]
fn ended_at_is_never_before_occurred_at() {
    let mut e = typed(Some("Ada"), None);
    e.ended_at = Some(now() - Duration::seconds(1));
    invalid(e.validate(), "ended_at");
    e.ended_at = Some(now());
    assert!(e.validate().is_ok());
    e.ended_at = Some(now() + Duration::hours(2));
    assert!(e.validate().is_ok());
}

#[test]
fn future_times_are_clamped_to_now() {
    let later = now() + Duration::minutes(5);
    assert_eq!(clamp(later, now()), now());
    let earlier = now() - Duration::minutes(5);
    assert_eq!(clamp(earlier, now()), earlier);

    let mut e = NewEncounter {
        raw: Some("  299987$AAIW1126$Ada$Lovelace$Acme \n".into()),
        ..NewEncounter::new(ctx(), later)
    };
    e.ended_at = Some(later + Duration::hours(1));
    let member = MemberId(Uuid::from_u128(3));
    let enc = prepare(
        EncounterId(Uuid::from_u128(1)),
        tenant(),
        e,
        &ReadPolicy::default(),
        Some(member),
        now(),
    )
    .unwrap();
    assert_eq!(enc.occurred_at, now());
    assert_eq!(enc.ended_at, Some(now()));
    assert_eq!(
        enc.raw.as_deref(),
        Some("299987$AAIW1126$Ada$Lovelace$Acme")
    );
    let reading = enc.reading.unwrap();
    assert_eq!(reading.format, Format::Sema2026);
    assert_eq!(reading.organization.as_deref(), Some("Acme"));
    assert_eq!(enc.recorded_by, Some(member));
    assert_eq!((enc.created_at, enc.updated_at), (now(), now()));
    assert_eq!(enc.person, None);
}

#[test]
fn decode_false_keeps_raw_and_reads_nothing() {
    let e = NewEncounter {
        raw: Some("299987$AAIW1126$Ada$Lovelace$Acme".into()),
        ..NewEncounter::new(ctx(), now())
    };
    let policy = ReadPolicy {
        decode: false,
        ..ReadPolicy::default()
    };
    let enc = prepare(
        EncounterId(Uuid::from_u128(1)),
        tenant(),
        e,
        &policy,
        None,
        now(),
    )
    .unwrap();
    assert_eq!(enc.reading.unwrap().format, Format::Unknown);
    assert!(enc.raw.is_some());
}

#[test]
fn typed_encounters_have_no_reading() {
    let enc = prepare(
        EncounterId(Uuid::from_u128(1)),
        tenant(),
        typed(Some("Ada"), None),
        &ReadPolicy::default(),
        None,
        now(),
    )
    .unwrap();
    assert_eq!((enc.raw, enc.reading), (None, None));
}

#[test]
fn prepare_rejects_what_validate_rejects() {
    let r = prepare(
        EncounterId(Uuid::from_u128(1)),
        tenant(),
        typed(None, None),
        &ReadPolicy::default(),
        None,
        now(),
    );
    assert!(matches!(r, Err(EncountersError::Invalid { .. })));
}

#[test]
fn key_strings() {
    let client = Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_0001);
    let raw = NewEncounter {
        raw: Some(" abc\n".into()),
        ..NewEncounter::new(ctx(), now())
    };
    let k = key(tenant(), &raw, client);
    assert!(matches!(k, EncounterKey::Raw { .. }));
    // sha256("abc")
    assert_eq!(
        k.to_string(),
        format!(
            "enc:{}:gathering:g-1:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            tenant()
        )
    );
    let other_ctx = NewEncounter {
        context: ContextRef::new("place", "g-1").unwrap(),
        ..raw
    };
    assert_ne!(key(tenant(), &other_ctx, client), k);
    let t = key(tenant(), &typed(Some("Ada"), None), client);
    assert_eq!(t, EncounterKey::Client(client));
    assert_eq!(t.to_string(), format!("enc:client:{client}"));
    let blank = NewEncounter {
        raw: Some("  ".into()),
        ..typed(Some("Ada"), None)
    };
    assert_eq!(key(tenant(), &blank, client), EncounterKey::Client(client));
}

#[test]
fn wire_shape_round_trips() {
    let e = NewEncounter {
        raw: Some("abc".into()),
        ..NewEncounter::new(ctx(), now())
    };
    let json = serde_json::to_value(&e).unwrap();
    assert_eq!(json["context"]["kind"], "gathering");
    let back: NewEncounter = serde_json::from_value(serde_json::json!({
        "context": {"kind": "gathering", "id": "g-1"},
        "raw": "abc",
        "occurred_at": "2026-03-14T15:00:00Z"
    }))
    .unwrap();
    assert_eq!(back, e);
}
