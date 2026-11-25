//! A [`tower_sessions::SessionStore`] over any `mbr-auth-core` session store.
//!
//! This is a **migration shim**: a service that already runs `tower-sessions` middleware (nats-map)
//! can move its session rows into the shared `auth_sessions` table, then adopt the `mbr-auth-axum`
//! cookies and extractors later without a second migration. New services should not use it; the
//! `/auth/*` routes and `SessionUser` never look at these rows.
//!
//! Each tower-sessions record becomes one [`Session`] row:
//!
//! | tower-sessions          | `auth_sessions`                                        |
//! |-------------------------|--------------------------------------------------------|
//! | `Record.id`             | `token_hash = sha256(id)`; the id is never stored      |
//! | `Record.data`           | `identity.claims["tower_sessions"]` (opaque JSON)      |
//! | `Record.expiry_date`    | `expires_at` and `idle_expires_at`                     |
//! | —                       | `provider = "tower-sessions"`, `user_id = tower-sessions#<id>` |
//!
//! `save` is a delete-then-insert, not an atomic update; two concurrent saves of the same record
//! keep the last writer, which is also what `tower-sessions`' own stores guarantee.

use std::collections::{BTreeSet, HashMap};
use std::time::SystemTime;

use mbr_auth_core::{Identity, Session, SessionScope, SessionStore, StoreError, TokenHash};
use tower_sessions::session::{Id, Record};
use tower_sessions::session_store::{self, Error};

/// Provider name written to every row this adapter owns.
pub const PROVIDER: &str = "tower-sessions";
/// The `identity.claims` key holding the record's data.
pub const DATA_CLAIM: &str = "tower_sessions";
/// How many fresh ids `create` tries before giving up on a collision streak.
const CREATE_ATTEMPTS: usize = 8;

/// [`tower_sessions::SessionStore`] for an `mbr-auth-core` [`SessionStore`].
#[derive(Clone, Debug)]
pub struct SessionStoreAdapter<S> {
    store: S,
}

impl<S: SessionStore + std::fmt::Debug + Clone + 'static> SessionStoreAdapter<S> {
    /// Wrap `store`. Pass a `SharedSessionStore` to erase the concrete type.
    pub const fn new(store: S) -> Self {
        Self { store }
    }

    /// The wrapped store.
    pub const fn inner(&self) -> &S {
        &self.store
    }

    fn session(record: &Record, now: SystemTime) -> Result<Session, Error> {
        let id = record.id.to_string();
        let data = serde_json::to_value(&record.data).map_err(|e| Error::Encode(e.to_string()))?;
        let mut claims = serde_json::Map::new();
        claims.insert(DATA_CLAIM.to_owned(), data);
        let identity = Identity {
            subject: id,
            issuer: PROVIDER.to_owned(),
            email: None,
            display_name: None,
            roles: BTreeSet::default(),
            claims,
            memberships: mbr_auth_core::Memberships::default(),
        };
        let expires_at = SystemTime::from(record.expiry_date);
        Ok(Session {
            token_hash: hash(&record.id),
            user_id: identity.user_id(),
            identity,
            provider: PROVIDER.to_owned(),
            scope: SessionScope::Full,
            created_at: now,
            last_seen: now,
            expires_at,
            idle_expires_at: expires_at,
            authz_epoch: 0,
            refresh_token: None,
        })
    }

    fn record(id: Id, session: &Session) -> Result<Record, Error> {
        if session.provider != PROVIDER {
            return Err(Error::Decode(format!(
                "session row belongs to provider {:?}, not tower-sessions",
                session.provider
            )));
        }
        let data: HashMap<String, serde_json::Value> = session
            .identity
            .claims
            .get(DATA_CLAIM)
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|e| Error::Decode(e.to_string()))?
            .unwrap_or_default();
        Ok(Record {
            id,
            data,
            expiry_date: session.expires_at.min(session.idle_expires_at).into(),
        })
    }
}

fn hash(id: &Id) -> TokenHash {
    TokenHash::of_str(&id.to_string())
}

fn backend(e: &StoreError) -> Error {
    Error::Backend(e.to_string())
}

#[async_trait::async_trait]
impl<S> tower_sessions::SessionStore for SessionStoreAdapter<S>
where
    S: SessionStore + std::fmt::Debug + Clone + 'static,
{
    async fn create(&self, record: &mut Record) -> session_store::Result<()> {
        for _ in 0..CREATE_ATTEMPTS {
            let session = Self::session(record, SystemTime::now())?;
            match self.store.insert(&session).await {
                Ok(()) => return Ok(()),
                Err(StoreError::Conflict) => record.id = Id::default(),
                Err(e) => return Err(backend(&e)),
            }
        }
        Err(Error::Backend(format!(
            "no free session id after {CREATE_ATTEMPTS} attempts"
        )))
    }

    async fn save(&self, record: &Record) -> session_store::Result<()> {
        let session = Self::session(record, SystemTime::now())?;
        self.store
            .remove(&session.token_hash)
            .await
            .map_err(|e| backend(&e))?;
        self.store.insert(&session).await.map_err(|e| backend(&e))
    }

    async fn load(&self, id: &Id) -> session_store::Result<Option<Record>> {
        let Some(session) = self.store.find(&hash(id)).await.map_err(|e| backend(&e))? else {
            return Ok(None);
        };
        let now = SystemTime::now();
        if session.expires_at <= now || session.idle_expires_at <= now {
            return Ok(None);
        }
        Self::record(*id, &session).map(Some)
    }

    async fn delete(&self, id: &Id) -> session_store::Result<()> {
        self.store
            .remove(&hash(id))
            .await
            .map(drop)
            .map_err(|e| backend(&e))
    }
}

#[async_trait::async_trait]
impl<S> tower_sessions::ExpiredDeletion for SessionStoreAdapter<S>
where
    S: SessionStore + std::fmt::Debug + Clone + 'static,
{
    /// Sweeps **every** expired row in the shared table, not only tower-sessions ones.
    async fn delete_expired(&self) -> session_store::Result<()> {
        self.store
            .sweep(SystemTime::now())
            .await
            .map(drop)
            .map_err(|e| backend(&e))
    }
}
