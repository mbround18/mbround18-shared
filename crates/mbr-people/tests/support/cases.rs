//! `PersonStore` conformance, shared by the mem and Postgres tests.
#![allow(clippy::unwrap_used, dead_code, unreachable_pub)]

use chrono::{DateTime, TimeZone, Utc};
use mbr_codes::{CodeId, read};
use mbr_people::{MergeReason, PeopleError, Person, PersonInput, PersonStore, suggestions};
use mbr_tenancy::{PersonId, PersonalData, RetentionPolicy, TenantId};
use uuid::Uuid;

pub fn t(min: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 8, 10, min, 0).unwrap()
}

pub const fn pid(n: u128) -> PersonId {
    PersonId(Uuid::from_u128(n))
}

pub const A: TenantId = TenantId(Uuid::from_u128(0xA));
pub const B: TenantId = TenantId(Uuid::from_u128(0xB));

pub fn badge(n: u128, tenant: TenantId, raw: &str, at: u32) -> Person {
    Person::create(
        pid(n),
        tenant,
        PersonInput::default(),
        Some((&read(raw), Some("sema2026"))),
        t(at),
    )
    .unwrap()
}

pub fn typed(n: u128, tenant: TenantId, name: &str, email: &str, at: u32) -> Person {
    let input = PersonInput {
        name: Some(name.into()),
        email: Some(email.into()),
        ..PersonInput::default()
    };
    Person::create(pid(n), tenant, input, None, t(at)).unwrap()
}

pub async fn round_trip<S: PersonStore>(s: &S) {
    let p = badge(1, A, "1001$X$Ada$Lovelace$Engines", 0);
    s.insert(p.clone()).await.unwrap();
    assert_eq!(s.get(A, pid(1)).await.unwrap(), Some(p.clone()));
    assert_eq!(s.get(B, pid(1)).await.unwrap(), None, "tenant-scoped");
    let code = CodeId::new("sema2026", "1001");
    assert_eq!(s.find_by_code(A, &code).await.unwrap(), Some(p.clone()));
    assert_eq!(s.find_by_code(B, &code).await.unwrap(), None);

    let mut edited = p.clone();
    edited
        .apply_typed(
            PersonInput {
                phone: Some("+1 555 0100".into()),
                ..PersonInput::default()
            },
            t(5),
        )
        .unwrap();
    s.update(edited.clone()).await.unwrap();
    assert_eq!(s.get(A, pid(1)).await.unwrap(), Some(edited));
    assert_eq!(s.list(A).await.unwrap().len(), 1);
    assert_eq!(s.list(B).await.unwrap(), Vec::new());

    let mut stranger = badge(9, B, "9$X$Not$Here$Co", 0);
    stranger.id = pid(1);
    assert!(
        matches!(s.update(stranger).await, Err(PeopleError::NotFound(_))),
        "other tenant's id"
    );
}

pub async fn code_has_one_owner<S: PersonStore>(s: &S) {
    s.insert(badge(1, A, "2002$X$Ada$Lovelace$Engines", 0))
        .await
        .unwrap();
    let dup = badge(2, A, "2002$X$Someone$Else$Co", 1);
    assert!(matches!(
        s.insert(dup).await,
        Err(PeopleError::CodeTaken { .. })
    ));
    assert_eq!(
        s.get(A, pid(2)).await.unwrap(),
        None,
        "nothing half-written"
    );
    s.insert(badge(3, B, "2002$X$Ada$Lovelace$Engines", 0))
        .await
        .unwrap();
}

pub async fn suggest_merge_dismiss<S: PersonStore>(s: &S) {
    s.insert(typed(1, A, "Ada", "ADA@example.com", 0))
        .await
        .unwrap();
    s.insert(typed(2, A, "Ada L.", " ada@example.com", 1))
        .await
        .unwrap();
    s.insert(typed(3, A, "Bob", "bob@example.com", 2))
        .await
        .unwrap();
    s.insert(typed(4, A, "Bob B.", "bob@example.com", 3))
        .await
        .unwrap();
    s.insert(typed(5, B, "Ada", "ada@example.com", 0))
        .await
        .unwrap();

    let got = suggestions(s, A).await.unwrap();
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!((got[0].keep, got[0].other), (pid(1), pid(2)));
    assert_eq!(
        got[0].reason,
        MergeReason::SharedEmail("ada@example.com".into())
    );

    s.dismiss(A, pid(4), pid(3)).await.unwrap();
    s.dismiss(A, pid(3), pid(4)).await.unwrap();
    assert_eq!(s.dismissed(A).await.unwrap(), vec![(pid(3), pid(4))]);
    assert_eq!(suggestions(s, A).await.unwrap().len(), 1);

    let merged = s.merge(A, pid(1), pid(2), t(10)).await.unwrap();
    assert_eq!(merged.aliases, vec![pid(2)]);
    assert_eq!(merged.name.as_ref().unwrap().value, "Ada");
    assert_eq!(
        s.get(A, pid(2)).await.unwrap(),
        Some(merged.clone()),
        "alias resolves"
    );
    assert_eq!(s.list(A).await.unwrap().len(), 3);
    assert_eq!(suggestions(s, A).await.unwrap(), Vec::new());
    assert!(matches!(
        s.merge(A, pid(1), pid(99), t(11)).await,
        Err(PeopleError::NotFound(_))
    ));
    assert!(
        matches!(
            s.merge(A, pid(1), pid(5), t(11)).await,
            Err(PeopleError::NotFound(_))
        ),
        "other tenant"
    );
}

pub async fn merge_moves_codes<S: PersonStore>(s: &S) {
    s.insert(badge(1, A, "3003$X$Ada$Lovelace$Engines", 0))
        .await
        .unwrap();
    s.insert(badge(2, A, "3004$X$Ada$Lovelace$Engines", 1))
        .await
        .unwrap();
    s.merge(A, pid(1), pid(2), t(5)).await.unwrap();
    let by_code = s
        .find_by_code(A, &CodeId::new("sema2026", "3004"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(by_code.id, pid(1));
    assert_eq!(by_code.code_ids.len(), 2);
}

pub async fn personal_data<S: PersonStore + PersonalData>(s: &S) {
    s.insert(badge(1, A, "4001$X$Ada$Lovelace$Engines", 0))
        .await
        .unwrap();
    s.insert(badge(2, A, "4002$X$Bob$Babbage$Mills", 30))
        .await
        .unwrap();
    s.insert(badge(3, B, "4003$X$Cy$Other$Co", 0))
        .await
        .unwrap();
    assert_eq!(s.kind(), "person");
    let out = s.export_person(A, pid(1)).await.unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["name"]["value"], "Ada Lovelace");
    assert_eq!(
        s.export_person(B, pid(1)).await.unwrap(),
        Vec::<serde_json::Value>::new()
    );

    assert_eq!(s.purge_before(A, t(10)).await.unwrap(), 1);
    assert_eq!(s.get(A, pid(1)).await.unwrap(), None);
    assert!(
        s.get(B, pid(3)).await.unwrap().is_some(),
        "other tenant untouched"
    );
    assert_eq!(s.delete_person(A, pid(2)).await.unwrap(), 1);
    assert_eq!(s.list(A).await.unwrap(), Vec::new());
    let _ = RetentionPolicy::months(1);
}
