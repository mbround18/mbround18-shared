//! `ChallengeStore`: `auth_challenges`.

use std::time::SystemTime;

use mbr_auth_core::challenge::{Challenge, ChallengeKind, ChallengeStore};
use mbr_auth_core::{StoreError, UserId};
use mbr_store_mongo::bson::{DateTime, doc};
use serde::{Deserialize, Serialize};
use tracing::Instrument as _;

use crate::MongoAuthStore;
use crate::error::{corrupt, db, op_span};
use crate::time::{from_bson, to_bson};

/// One `auth_challenges` document. The payload is JSON text so any JSON value round-trips exactly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ChallengeDoc {
    #[serde(rename = "_id")]
    id: String,
    kind: String,
    user_id: Option<String>,
    payload: String,
    created_at: DateTime,
    expires_at: DateTime,
}

fn parse_kind(s: &str) -> Result<ChallengeKind, StoreError> {
    match s {
        "oidc_login" => Ok(ChallengeKind::OidcLogin),
        "passkey_register" => Ok(ChallengeKind::PasskeyRegister),
        "passkey_login" => Ok(ChallengeKind::PasskeyLogin),
        other => Err(corrupt(format!("unknown challenge kind {other:?}"))),
    }
}

impl TryFrom<&Challenge> for ChallengeDoc {
    type Error = StoreError;

    fn try_from(c: &Challenge) -> Result<Self, StoreError> {
        Ok(Self {
            id: c.id.clone(),
            kind: c.kind.as_str().to_owned(),
            user_id: c.user_id.as_ref().map(|u| u.as_str().to_owned()),
            payload: serde_json::to_string(&c.payload).map_err(StoreError::serialization)?,
            created_at: to_bson(c.created_at),
            expires_at: to_bson(c.expires_at),
        })
    }
}

impl TryFrom<ChallengeDoc> for Challenge {
    type Error = StoreError;

    fn try_from(d: ChallengeDoc) -> Result<Self, StoreError> {
        Ok(Self {
            id: d.id,
            kind: parse_kind(&d.kind)?,
            user_id: d
                .user_id
                .map(|u| u.parse::<UserId>().map_err(StoreError::serialization))
                .transpose()?,
            payload: serde_json::from_str(&d.payload).map_err(StoreError::serialization)?,
            created_at: from_bson(d.created_at),
            expires_at: from_bson(d.expires_at),
        })
    }
}

impl MongoAuthStore {
    async fn insert_challenge(&self, c: &Challenge) -> Result<(), StoreError> {
        let doc = ChallengeDoc::try_from(c)?;
        self.challenges.insert_one(&doc).await.map_err(db)?;
        Ok(())
    }

    async fn take_challenge(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> Result<Option<Challenge>, StoreError> {
        // Read-and-delete in one server-side operation: two concurrent takes cannot both win. A
        // mismatched kind matches nothing, so the row stays; an expired row is consumed and hidden.
        let taken = self
            .challenges
            .find_one_and_delete(doc! { "_id": id, "kind": kind.as_str() })
            .await
            .map_err(db)?;
        match taken {
            Some(d) if d.expires_at <= to_bson(now) => Ok(None),
            Some(d) => Challenge::try_from(d).map(Some),
            None => Ok(None),
        }
    }

    async fn sweep_challenges(&self, now: SystemTime) -> Result<u64, StoreError> {
        let done = self
            .challenges
            .delete_many(doc! { "expires_at": { "$lte": to_bson(now) } })
            .await
            .map_err(db)?;
        Ok(done.deleted_count)
    }
}

impl ChallengeStore for MongoAuthStore {
    async fn insert(&self, c: &Challenge) -> Result<(), StoreError> {
        self.insert_challenge(c)
            .instrument(op_span!("challenge_insert"))
            .await
    }

    async fn take(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> Result<Option<Challenge>, StoreError> {
        self.take_challenge(id, kind, now)
            .instrument(op_span!("challenge_take"))
            .await
    }

    async fn sweep(&self, now: SystemTime) -> Result<u64, StoreError> {
        self.sweep_challenges(now)
            .instrument(op_span!("challenge_sweep"))
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use mbr_auth_testkit::conformance::session_store::challenge;
    use mbr_store_mongo::bson;
    use mbr_testkit::{Clock as _, FakeClock};
    use serde_json::json;

    use super::*;

    #[test]
    fn document_round_trips_through_bson() {
        let clock = FakeClock::new(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        let mut c = challenge("c1", ChallengeKind::PasskeyLogin, clock.now());
        c.payload =
            json!({ "n": null, "big": u64::MAX, "s": "ünïcødé", "nested": { "a": [1, 2] } });
        let raw = bson::serialize_to_document(&ChallengeDoc::try_from(&c).unwrap()).unwrap();
        assert_eq!(raw.get_str("kind").unwrap(), "passkey_login");
        let back: ChallengeDoc = bson::deserialize_from_document(raw).unwrap();
        assert_eq!(Challenge::try_from(back).unwrap(), c);
    }

    #[test]
    fn kinds_parse_back() {
        for kind in [
            ChallengeKind::OidcLogin,
            ChallengeKind::PasskeyRegister,
            ChallengeKind::PasskeyLogin,
        ] {
            assert_eq!(parse_kind(kind.as_str()).unwrap(), kind);
        }
        assert!(matches!(
            parse_kind("magic_link"),
            Err(StoreError::Serialization(_))
        ));
    }
}
