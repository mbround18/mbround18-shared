//! T035: the spec's C5 test cases (tag sets, notes, follow-ups; `fixtures/tags.json` is shared
//! with `tests/wasm.rs`).
#![allow(clippy::unwrap_used, missing_docs)]

use chrono::{DateTime, TimeZone, Utc};
use mbr_annotations::{
    Annotations, AnnotationsError, FollowUp, LEAD_PRESET, NOTE_MAX, TagSet, normalise_tags,
};
use mbr_tenancy::{PersonId, SubjectRef, TenantId};
use serde_json::Value;
use uuid::Uuid;

const T: TenantId = TenantId(Uuid::from_u128(1));

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| (*x).to_owned()).collect()
}

fn at(h: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 8, h, 0, 0).unwrap()
}

fn lead_set() -> TagSet {
    TagSet::new(T, "encounter", LEAD_PRESET).unwrap()
}

fn subject() -> SubjectRef {
    SubjectRef::new("encounter", "e-1").unwrap()
}

#[test]
fn fixture_table() {
    let table: Value = serde_json::from_str(include_str!("../fixtures/tags.json")).unwrap();
    let set: Vec<String> = serde_json::from_value(table["set"].clone()).unwrap();
    assert_eq!(set, s(&LEAD_PRESET));
    let tag_set = TagSet::new(T, "encounter", set.clone()).unwrap();
    for case in table["cases"].as_array().unwrap() {
        let input: Vec<String> = serde_json::from_value(case["input"].clone()).unwrap();
        let got = tag_set.normalise(&input);
        assert_eq!(
            normalise_tags(&set, &input).ok(),
            got.as_ref().ok().cloned()
        );
        if let Some(bad) = case["error"].as_str() {
            match got {
                Err(AnnotationsError::UnknownTag(t)) => assert_eq!(t, bad, "{}", case["name"]),
                other => panic!("{}: {other:?}", case["name"]),
            }
        } else {
            let want: Vec<String> = serde_json::from_value(case["expect"].clone()).unwrap();
            assert_eq!(got.unwrap(), want, "case: {}", case["name"]);
        }
    }
}

#[test]
fn hot_samples_hot_is_hot_samples_and_unknown_is_rejected() {
    let set = lead_set();
    assert_eq!(
        set.normalise(&s(&["hot", "samples", "hot"])).unwrap(),
        s(&["hot", "samples"])
    );
    assert!(matches!(
        set.normalise(&s(&["warm"])),
        Err(AnnotationsError::UnknownTag(t)) if t == "warm"
    ));
}

#[test]
fn tag_sets_are_checked() {
    assert!(
        TagSet::new(T, "encounter", ["a", "a"]).is_err(),
        "duplicate"
    );
    assert!(TagSet::new(T, "encounter", ["Hot"]).is_err(), "upper case");
    assert!(TagSet::new(T, "encounter", ["-x"]).is_err(), "leading dash");
    assert!(
        TagSet::new(T, "encounter", ["x".repeat(33)]).is_err(),
        "too long"
    );
    assert!(TagSet::new(T, "encounter", ["x".repeat(32)]).is_ok());
    assert!(TagSet::new(T, "Encounter", ["x"]).is_err(), "kind rule");
    assert!(TagSet::new(T, "", ["x"]).is_err(), "empty kind");
    let set = TagSet::new(T, "person", ["9-lives", "a_b"]).unwrap();
    assert_eq!(set.tags, s(&["9-lives", "a_b"]));
    assert_eq!(set.subject_kind, "person");
}

#[test]
fn set_tags_follows_the_set_and_its_kind() {
    let mut a = Annotations::new(subject());
    a.set_tags(&lead_set(), &s(&["quote", "hot", "hot"]))
        .unwrap();
    assert_eq!(a.tags, s(&["hot", "quote"]));
    let people = TagSet::new(T, "person", ["vip"]).unwrap();
    assert!(a.set_tags(&people, &s(&["vip"])).is_err(), "kind mismatch");
    assert_eq!(a.tags, s(&["hot", "quote"]), "unchanged after an error");
}

#[test]
fn a_tag_removed_from_the_set_stays_on_existing_subjects() {
    let mut a = Annotations::new(subject());
    a.set_tags(&lead_set(), &s(&["hot", "shoot"])).unwrap();

    let trimmed = TagSet::new(T, "encounter", ["hot", "samples"]).unwrap();
    // Storing the subject again with its current tags keeps the removed one.
    a.set_tags(&trimmed, &s(&["shoot", "hot", "samples"]))
        .unwrap();
    assert_eq!(a.tags, s(&["hot", "samples", "shoot"]));

    // A new subject cannot take the removed tag.
    let mut b = Annotations::new(SubjectRef::new("encounter", "e-2").unwrap());
    assert!(matches!(
        b.set_tags(&trimmed, &s(&["shoot"])),
        Err(AnnotationsError::UnknownTag(t)) if t == "shoot"
    ));

    // Once dropped, it cannot come back.
    a.set_tags(&trimmed, &s(&["hot"])).unwrap();
    assert_eq!(a.tags, s(&["hot"]));
    assert!(a.set_tags(&trimmed, &s(&["shoot"])).is_err());
}

#[test]
fn note_is_capped_at_4000_and_blank_is_absent() {
    let mut a = Annotations::new(subject());
    a.set_note(Some("x".repeat(NOTE_MAX))).unwrap();
    assert_eq!(a.note.as_deref().map(str::len), Some(4000));
    let err = a.set_note(Some("é".repeat(4001))).unwrap_err();
    assert!(
        matches!(err, AnnotationsError::Invalid { field: "note", .. }),
        "{err}"
    );
    assert_eq!(
        a.note.as_deref().map(str::len),
        Some(4000),
        "rejected, not truncated, and the old note is kept"
    );
    a.set_note(Some("  line one\n\n  line two  ".into()))
        .unwrap();
    assert_eq!(a.note.as_deref(), Some("line one\n\n  line two"));
    a.set_note(Some(" \n\t".into())).unwrap();
    assert_eq!(a.note, None);
    a.set_note(Some(format!("  {}  ", "y".repeat(4000))))
        .unwrap();
    assert_eq!(
        a.note.as_deref().map(str::len),
        Some(4000),
        "cap counts after trimming"
    );
}

#[test]
fn done_twice_keeps_the_first_done_at_and_reopen_clears_it() {
    let mut f = FollowUp::default();
    assert!(!f.is_done());
    f.mark_done(at(9));
    f.mark_done(at(10));
    assert_eq!(f.done_at, Some(at(9)));
    assert!(f.is_done());
    f.reopen();
    assert_eq!(f.done_at, None);
    f.mark_done(at(11));
    assert_eq!(f.done_at, Some(at(11)));

    let mut a = Annotations::new(SubjectRef::person(PersonId(Uuid::from_u128(5))));
    a.mark_done(at(1));
    a.mark_done(at(2));
    assert_eq!(a.follow_up.done_at, Some(at(1)));
    a.reopen();
    assert_eq!(a.follow_up, FollowUp::default());
}

#[test]
fn annotations_round_trip_through_json() {
    let mut a = Annotations::new(subject());
    a.set_tags(&lead_set(), &s(&["hot"])).unwrap();
    a.set_note(Some("call back".into())).unwrap();
    a.mark_done(at(3));
    let json = serde_json::to_value(&a).unwrap();
    assert_eq!(json["follow_up"]["done_at"], "2026-11-08T03:00:00Z");
    let back: Annotations = serde_json::from_value(json).unwrap();
    assert_eq!(back, a);
}
