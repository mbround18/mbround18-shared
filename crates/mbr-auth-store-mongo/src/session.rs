//! `SessionStore`: `auth_sessions` and `auth_user_epochs`.

use std::time::SystemTime;

use futures::TryStreamExt as _;
use mbr_auth_core::session::{Session, SessionScope, SessionStore};
use mbr_auth_core::{Identity, StoreError, TokenHash, UserId};
use mbr_store_mongo::bson::{Bson, DateTime, doc};
use mbr_store_mongo::mongodb::options::ReturnDocument;
use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Serialize};
use tracing::Instrument as _;

use crate::MongoAuthStore;
use crate::error::{corrupt, count, db, int_field, op_span};
use crate::time::{from_bson, now, to_bson};

/// One `auth_sessions` document. `gc_at` is `min(expires_at, idle_expires_at)`, the field the
/// TTL index and `sweep` act on; `touch` keeps it current.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SessionDoc {
    #[serde(rename = "_id")]
    token_hash: String,
    user_id: String,
    identity: String,
    provider: String,
    scope: String,
    created_at: DateTime,
    last_seen: DateTime,
    expires_at: DateTime,
    idle_expires_at: DateTime,
    gc_at: DateTime,
    authz_epoch: i64,
    refresh_token: Option<String>,
}

impl TryFrom<&Session> for SessionDoc {
    type Error = StoreError;

    fn try_from(s: &Session) -> Result<Self, StoreError> {
        Ok(Self {
            token_hash: s.token_hash.as_str().to_owned(),
            user_id: s.user_id.as_str().to_owned(),
            identity: serde_json::to_string(&s.identity).map_err(StoreError::serialization)?,
            provider: s.provider.clone(),
            scope: scope_str(s.scope)?.to_owned(),
            created_at: to_bson(s.created_at),
            last_seen: to_bson(s.last_seen),
            expires_at: to_bson(s.expires_at),
            idle_expires_at: to_bson(s.idle_expires_at),
            gc_at: to_bson(s.expires_at.min(s.idle_expires_at)),
            authz_epoch: i64::try_from(s.authz_epoch)
                .map_err(|_| corrupt(format!("authz_epoch {} overflows", s.authz_epoch)))?,
            refresh_token: s
                .refresh_token
                .as_ref()
                .map(|t| t.expose_secret().to_owned()),
        })
    }
}

impl TryFrom<SessionDoc> for Session {
    type Error = StoreError;

    fn try_from(d: SessionDoc) -> Result<Self, StoreError> {
        let identity: Identity =
            serde_json::from_str(&d.identity).map_err(StoreError::serialization)?;
        Ok(Self {
            token_hash: d
                .token_hash
                .parse::<TokenHash>()
                .map_err(StoreError::serialization)?,
            user_id: d
                .user_id
                .parse::<UserId>()
                .map_err(StoreError::serialization)?,
            identity,
            provider: d.provider,
            scope: parse_scope(&d.scope)?,
            created_at: from_bson(d.created_at),
            last_seen: from_bson(d.last_seen),
            expires_at: from_bson(d.expires_at),
            idle_expires_at: from_bson(d.idle_expires_at),
            authz_epoch: count(d.authz_epoch)?,
            refresh_token: d.refresh_token.map(SecretString::from),
        })
    }
}

fn scope_str(scope: SessionScope) -> Result<&'static str, StoreError> {
    match scope {
        SessionScope::Full => Ok("full"),
        SessionScope::CredentialManagement => Ok("credential_management"),
        other => Err(corrupt(format!("unknown session scope {other:?}"))),
    }
}

fn parse_scope(s: &str) -> Result<SessionScope, StoreError> {
    match s {
        "full" => Ok(SessionScope::Full),
        "credential_management" => Ok(SessionScope::CredentialManagement),
        other => Err(corrupt(format!("unknown session scope {other:?}"))),
    }
}

impl MongoAuthStore {
    async fn insert_session(&self, s: &Session) -> Result<(), StoreError> {
        let session = SessionDoc::try_from(s)?;
        let current = self.read_epoch(&s.user_id).await?;
        if current > s.authz_epoch {
            tracing::debug!(
                target: "mbr_auth",
                user = %s.user_id,
                "session inserted with an epoch older than the user's current one"
            );
        }
        self.sessions.insert_one(&session).await.map_err(db)?;
        Ok(())
    }

    async fn find_session(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        self.sessions
            .find_one(doc! { "_id": hash.as_str() })
            .await
            .map_err(db)?
            .map(Session::try_from)
            .transpose()
    }

    async fn touch_session(
        &self,
        hash: &TokenHash,
        now: SystemTime,
        idle_until: SystemTime,
    ) -> Result<(), StoreError> {
        let idle_until = to_bson(idle_until);
        // A pipeline update so `gc_at` is recomputed from the stored `expires_at` in the same
        // atomic write.
        self.sessions
            .update_one(
                doc! { "_id": hash.as_str() },
                vec![doc! { "$set": {
                    "last_seen": to_bson(now),
                    "idle_expires_at": idle_until,
                    "gc_at": { "$min": ["$expires_at", idle_until] },
                } }],
            )
            .await
            .map_err(db)?;
        Ok(())
    }

    async fn remove_session(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        self.sessions
            .find_one_and_delete(doc! { "_id": hash.as_str() })
            .await
            .map_err(db)?
            .map(Session::try_from)
            .transpose()
    }

    async fn remove_sessions_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        let ids: Vec<String> = self
            .sessions
            .clone_with_type::<mbr_store_mongo::bson::Document>()
            .find(doc! { "user_id": user.as_str() })
            .projection(doc! { "_id": 1 })
            .sort(doc! { "created_at": 1, "_id": 1 })
            .await
            .map_err(db)?
            .try_filter_map(|d| async move { Ok(d.get_str("_id").ok().map(str::to_owned)) })
            .try_collect()
            .await
            .map_err(db)?;
        // Each delete is atomic; a session removed concurrently by someone else is not returned.
        let mut removed = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(d) = self
                .sessions
                .find_one_and_delete(doc! { "_id": id, "user_id": user.as_str() })
                .await
                .map_err(db)?
            {
                removed.push(Session::try_from(d)?);
            }
        }
        Ok(removed)
    }

    async fn list_sessions_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        let docs: Vec<SessionDoc> = self
            .sessions
            .find(doc! { "user_id": user.as_str() })
            .sort(doc! { "created_at": 1, "_id": 1 })
            .await
            .map_err(db)?
            .try_collect()
            .await
            .map_err(db)?;
        docs.into_iter().map(Session::try_from).collect()
    }

    async fn sweep_sessions(&self, now: SystemTime) -> Result<u64, StoreError> {
        let done = self
            .sessions
            .delete_many(doc! { "gc_at": { "$lte": to_bson(now) } })
            .await
            .map_err(db)?;
        Ok(done.deleted_count)
    }

    async fn read_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        let found = self
            .epochs
            .find_one(doc! { "_id": user.as_str() })
            .await
            .map_err(db)?;
        found.map_or(Ok(0), |d| count(int_field(&d, "authz_epoch")?))
    }

    async fn bump_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        // One atomic upsert; the server retries the duplicate-key race on `_id` itself.
        let doc = self
            .epochs
            .find_one_and_update(
                doc! { "_id": user.as_str() },
                doc! {
                    "$inc": { "authz_epoch": Bson::Int64(1) },
                    "$set": { "updated_at": now() },
                },
            )
            .upsert(true)
            .return_document(ReturnDocument::After)
            .await
            .map_err(db)?
            .ok_or_else(|| corrupt("epoch upsert returned no document"))?;
        count(int_field(&doc, "authz_epoch")?)
    }
}

impl SessionStore for MongoAuthStore {
    async fn insert(&self, session: &Session) -> Result<(), StoreError> {
        self.insert_session(session)
            .instrument(op_span!("insert"))
            .await
    }

    async fn find(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        self.find_session(hash).instrument(op_span!("find")).await
    }

    async fn touch(
        &self,
        hash: &TokenHash,
        now: SystemTime,
        idle_until: SystemTime,
    ) -> Result<(), StoreError> {
        self.touch_session(hash, now, idle_until)
            .instrument(op_span!("touch"))
            .await
    }

    async fn remove(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        self.remove_session(hash)
            .instrument(op_span!("remove"))
            .await
    }

    async fn remove_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        self.remove_sessions_for_user(user)
            .instrument(op_span!("remove_for_user"))
            .await
    }

    async fn sessions_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        self.list_sessions_for_user(user)
            .instrument(op_span!("sessions_for_user"))
            .await
    }

    async fn sweep(&self, now: SystemTime) -> Result<u64, StoreError> {
        self.sweep_sessions(now).instrument(op_span!("sweep")).await
    }

    async fn authz_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        self.read_epoch(user)
            .instrument(op_span!("authz_epoch"))
            .await
    }

    async fn bump_authz_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        self.bump_epoch(user)
            .instrument(op_span!("bump_authz_epoch"))
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use mbr_auth_testkit::conformance::session_store::session;
    use mbr_store_mongo::bson;
    use mbr_testkit::{Clock as _, FakeClock};

    use super::*;

    fn clock() -> FakeClock {
        FakeClock::new(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
    }

    #[test]
    fn document_round_trips_through_bson() {
        let (_, s) = session("alice", clock().now(), 1);
        let d = SessionDoc::try_from(&s).unwrap();
        let raw = bson::serialize_to_document(&d).unwrap();
        assert_eq!(raw.get_str("_id").unwrap(), s.token_hash.as_str());
        assert!(matches!(raw.get("created_at"), Some(Bson::DateTime(_))));
        assert!(matches!(raw.get("gc_at"), Some(Bson::DateTime(_))));
        let back: SessionDoc = bson::deserialize_from_document(raw).unwrap();
        assert_eq!(Session::try_from(back).unwrap(), s);
    }

    #[test]
    fn gc_at_is_the_earlier_expiry() {
        let now = clock().now();
        let (_, mut s) = session("alice", now, 1);
        assert_eq!(
            from_bson(SessionDoc::try_from(&s).unwrap().gc_at),
            s.idle_expires_at
        );
        s.expires_at = now + Duration::from_secs(5);
        assert_eq!(
            from_bson(SessionDoc::try_from(&s).unwrap().gc_at),
            s.expires_at
        );
    }

    #[test]
    fn scope_mapping_is_total_and_strict() {
        for scope in [SessionScope::Full, SessionScope::CredentialManagement] {
            assert_eq!(parse_scope(scope_str(scope).unwrap()).unwrap(), scope);
        }
        assert!(matches!(
            parse_scope("root"),
            Err(StoreError::Serialization(_))
        ));
    }

    #[test]
    fn negative_epoch_is_corrupt() {
        let (_, s) = session("alice", clock().now(), 1);
        let mut d = SessionDoc::try_from(&s).unwrap();
        d.authz_epoch = -1;
        assert!(matches!(
            Session::try_from(d),
            Err(StoreError::Serialization(_))
        ));
    }

    #[test]
    fn document_holds_the_hash_not_the_token() {
        let (token, s) = session("alice", clock().now(), 1);
        let raw = bson::serialize_to_document(&SessionDoc::try_from(&s).unwrap()).unwrap();
        let text = raw.to_string();
        assert!(text.contains(s.token_hash.as_str()));
        assert!(!text.contains(token.expose_secret()));
    }
}
