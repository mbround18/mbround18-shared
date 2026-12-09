//! MongoDB store for `mbr-auth-core`.
//!
//! Sessions, users, authorization epochs and login challenges over the one client that
//! [`MongoStores`] owns. Only token hashes are stored, never plaintext session tokens. Times are
//! BSON dates (millisecond precision); identities and challenge payloads are stored as JSON text so
//! arbitrary claims round-trip exactly.
//!
//! Passkeys and recovery codes are not implemented yet: this store covers `SessionStore`,
//! `UserDirectory` and `ChallengeStore`, the bound of `AuthStateBuilder::store`. Use
//! `mbr-auth-store-postgres` or `mbr-auth-store-sqlite` when passkeys are needed.
//!
//! Every write is a single-document atomic operation, so a standalone server is enough (no
//! replica set, no transactions).

#![forbid(unsafe_code)]

mod challenge;
mod error;
mod health;
mod session;
mod time;
mod users;

use std::fmt::{self, Write as _};
use std::time::Duration;

use futures::TryStreamExt as _;
use mbr_store_mongo::bson::{Bson, Document, doc};
use mbr_store_mongo::mongodb::Collection;
use mbr_store_mongo::{IndexSpec, MongoStores};

pub use mbr_store_mongo::StoreError as MongoStoreError;

use crate::challenge::ChallengeDoc;
use crate::session::SessionDoc;

/// Sessions, keyed by token hash (`_id`).
pub const SESSIONS: &str = "auth_sessions";
/// User identities, keyed by user id (`_id`).
pub const USERS: &str = "auth_users";
/// Authorization epochs, keyed by user id (`_id`).
pub const USER_EPOCHS: &str = "auth_user_epochs";
/// Pending login and passkey challenges, keyed by challenge id (`_id`).
pub const CHALLENGES: &str = "auth_challenges";

/// `auth_sessions {user_id, created_at, _id}`: `sessions_for_user` and `remove_for_user`.
pub const SESSIONS_BY_USER_INDEX: &str = "user_id_created_at";
/// `auth_sessions {gc_at}` TTL index; `gc_at` is `min(expires_at, idle_expires_at)`.
pub const SESSIONS_TTL_INDEX: &str = "gc_at_ttl";
/// `auth_challenges {expires_at}` TTL index.
pub const CHALLENGES_TTL_INDEX: &str = "expires_at_ttl";

/// The indexes [`MongoAuthStore::new`] reconciles.
///
/// The TTL indexes only bound storage: the monitor runs about once a minute, so `sweep` and the
/// expiry checks in `take` remain the source of truth.
#[must_use]
pub fn indexes() -> Vec<IndexSpec> {
    vec![
        IndexSpec::new(
            SESSIONS,
            SESSIONS_BY_USER_INDEX,
            doc! { "user_id": 1, "created_at": 1, "_id": 1 },
        ),
        IndexSpec::new(SESSIONS, SESSIONS_TTL_INDEX, doc! { "gc_at": 1 })
            .expire_after(Duration::ZERO),
        IndexSpec::new(CHALLENGES, CHALLENGES_TTL_INDEX, doc! { "expires_at": 1 })
            .expire_after(Duration::ZERO),
    ]
}

/// The `mbr-auth-core` session, user and challenge ports over one MongoDB database.
///
/// `Clone` shares the client.
#[derive(Clone)]
pub struct MongoAuthStore {
    stores: MongoStores,
    sessions: Collection<SessionDoc>,
    users: Collection<Document>,
    epochs: Collection<Document>,
    challenges: Collection<ChallengeDoc>,
}

impl fmt::Debug for MongoAuthStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MongoAuthStore")
            .field("stores", &self.stores)
            .finish_non_exhaustive()
    }
}

impl MongoAuthStore {
    /// Use the database `stores` is connected to and reconcile [`indexes`] (idempotent).
    ///
    /// # Errors
    /// The server is unreachable, or an index of the same name exists with another definition
    /// (`Config`).
    pub async fn new(stores: &MongoStores) -> Result<Self, MongoStoreError> {
        stores.ensure_indexes(&indexes()).await?;
        Ok(Self::without_indexes(stores))
    }

    /// Wrap `stores` without touching indexes; reconcile [`indexes`] yourself.
    #[must_use]
    pub fn without_indexes(stores: &MongoStores) -> Self {
        Self {
            stores: stores.clone(),
            sessions: stores.collection(SESSIONS),
            users: stores.collection(USERS),
            epochs: stores.collection(USER_EPOCHS),
            challenges: stores.collection(CHALLENGES),
        }
    }

    /// The connection this store uses.
    #[must_use]
    pub const fn stores(&self) -> &MongoStores {
        &self.stores
    }

    /// Every document of every collection as relaxed extended JSON, for tests (never log this).
    pub async fn debug_dump(&self) -> String {
        let mut out = String::new();
        for name in [SESSIONS, USERS, USER_EPOCHS, CHALLENGES] {
            let docs: Result<Vec<Document>, _> = match self
                .stores
                .collection::<Document>(name)
                .find(doc! {})
                .sort(doc! { "_id": 1 })
                .await
            {
                Ok(cursor) => cursor.try_collect().await,
                Err(e) => Err(e),
            };
            out.push_str(name);
            out.push_str(": ");
            match docs {
                Ok(docs) => {
                    let json: Vec<_> = docs
                        .into_iter()
                        .map(|d| Bson::Document(d).into_relaxed_extjson())
                        .collect();
                    out.push_str(&serde_json::Value::Array(json).to_string());
                }
                Err(e) => {
                    let _ = write!(out, "<error: {}>", mbr_store_mongo::classify(e));
                }
            }
            out.push('\n');
        }
        out
    }
}
