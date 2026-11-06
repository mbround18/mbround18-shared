//! `SessionStore`: `auth_sessions` and `auth_user_epochs`.

use std::time::SystemTime;

use mbr_auth_core::session::{Session, SessionScope, SessionStore};
use mbr_auth_core::{Identity, StoreError, TokenHash, UserId};
use secrecy::{ExposeSecret, SecretString};
use sqlx::FromRow;
use sqlx::types::Json;
use time::OffsetDateTime;
use tracing::Instrument as _;

use crate::PgAuthStore;
use crate::error::{corrupt, count, map, op_span};
use crate::time::{from_db, to_db};

macro_rules! columns {
    () => {
        "token_hash, user_id, identity, provider, scope, created_at, last_seen, expires_at, \
         idle_expires_at, authz_epoch, refresh_token"
    };
}

#[derive(FromRow)]
struct Row {
    token_hash: String,
    user_id: String,
    identity: Json<Identity>,
    provider: String,
    scope: String,
    created_at: OffsetDateTime,
    last_seen: OffsetDateTime,
    expires_at: OffsetDateTime,
    idle_expires_at: OffsetDateTime,
    authz_epoch: i64,
    refresh_token: Option<String>,
}

impl TryFrom<Row> for Session {
    type Error = StoreError;

    fn try_from(r: Row) -> Result<Self, StoreError> {
        Ok(Self {
            token_hash: r
                .token_hash
                .parse::<TokenHash>()
                .map_err(StoreError::serialization)?,
            user_id: r
                .user_id
                .parse::<UserId>()
                .map_err(StoreError::serialization)?,
            identity: r.identity.0,
            provider: r.provider,
            scope: parse_scope(&r.scope)?,
            created_at: from_db(r.created_at),
            last_seen: from_db(r.last_seen),
            expires_at: from_db(r.expires_at),
            idle_expires_at: from_db(r.idle_expires_at),
            authz_epoch: count(r.authz_epoch)?,
            refresh_token: r.refresh_token.map(SecretString::from),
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

fn rows_to_sessions(rows: Vec<Row>) -> Result<Vec<Session>, StoreError> {
    rows.into_iter().map(Session::try_from).collect()
}

impl PgAuthStore {
    async fn insert_session(&self, s: &Session) -> Result<(), StoreError> {
        let scope = scope_str(s.scope)?;
        let epoch = i64::try_from(s.authz_epoch)
            .map_err(|_| corrupt(format!("authz_epoch {} overflows", s.authz_epoch)))?;
        // The epoch row is read `FOR UPDATE` so the insert cannot interleave with a
        // `bump_authz_epoch` on another replica.
        let mut tx = self.pool.begin().await.map_err(map)?;
        let current: Option<i64> = sqlx::query_scalar(
            "SELECT authz_epoch FROM auth_user_epochs WHERE user_id = $1 FOR UPDATE",
        )
        .bind(s.user_id.as_str())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map)?;
        if current.is_some_and(|c| c > epoch) {
            tracing::debug!(
                target: "mbr_auth",
                user = %s.user_id,
                "session inserted with an epoch older than the user's current one"
            );
        }
        sqlx::query(concat!(
            "INSERT INTO auth_sessions (",
            columns!(),
            ") \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)"
        ))
        .bind(s.token_hash.as_str())
        .bind(s.user_id.as_str())
        .bind(Json(&s.identity))
        .bind(&s.provider)
        .bind(scope)
        .bind(to_db(s.created_at))
        .bind(to_db(s.last_seen))
        .bind(to_db(s.expires_at))
        .bind(to_db(s.idle_expires_at))
        .bind(epoch)
        .bind(s.refresh_token.as_ref().map(ExposeSecret::expose_secret))
        .execute(&mut *tx)
        .await
        .map_err(map)?;
        tx.commit().await.map_err(map)
    }

    async fn find_session(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        sqlx::query_as::<_, Row>(concat!(
            "SELECT ",
            columns!(),
            " FROM auth_sessions WHERE token_hash = $1"
        ))
        .bind(hash.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?
        .map(Session::try_from)
        .transpose()
    }

    async fn touch_session(
        &self,
        hash: &TokenHash,
        now: SystemTime,
        idle_until: SystemTime,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE auth_sessions SET last_seen = $2, idle_expires_at = $3 WHERE token_hash = $1",
        )
        .bind(hash.as_str())
        .bind(to_db(now))
        .bind(to_db(idle_until))
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(())
    }

    async fn remove_session(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        sqlx::query_as::<_, Row>(concat!(
            "DELETE FROM auth_sessions WHERE token_hash = $1 RETURNING ",
            columns!(),
            ""
        ))
        .bind(hash.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?
        .map(Session::try_from)
        .transpose()
    }

    async fn remove_sessions_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        let rows = sqlx::query_as::<_, Row>(concat!(
            "DELETE FROM auth_sessions WHERE user_id = $1 RETURNING ",
            columns!(),
            ""
        ))
        .bind(user.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(map)?;
        let mut sessions = rows_to_sessions(rows)?;
        sessions.sort_by_key(|s| s.created_at);
        Ok(sessions)
    }

    async fn list_sessions_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        let rows = sqlx::query_as::<_, Row>(concat!(
            "SELECT ",
            columns!(),
            " FROM auth_sessions WHERE user_id = $1 \
             ORDER BY created_at ASC, token_hash ASC"
        ))
        .bind(user.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(map)?;
        rows_to_sessions(rows)
    }

    async fn sweep_sessions(&self, now: SystemTime) -> Result<u64, StoreError> {
        let done =
            sqlx::query("DELETE FROM auth_sessions WHERE LEAST(expires_at, idle_expires_at) <= $1")
                .bind(to_db(now))
                .execute(&self.pool)
                .await
                .map_err(map)?;
        Ok(done.rows_affected())
    }

    async fn read_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        let epoch: Option<i64> =
            sqlx::query_scalar("SELECT authz_epoch FROM auth_user_epochs WHERE user_id = $1")
                .bind(user.as_str())
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
        epoch.map_or(Ok(0), count)
    }

    async fn bump_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        let epoch: i64 = sqlx::query_scalar(
            "INSERT INTO auth_user_epochs (user_id, authz_epoch, updated_at) VALUES ($1, 1, now()) \
             ON CONFLICT (user_id) DO UPDATE \
             SET authz_epoch = auth_user_epochs.authz_epoch + 1, updated_at = now() \
             RETURNING authz_epoch",
        )
        .bind(user.as_str())
        .fetch_one(&self.pool)
        .await
        .map_err(map)?;
        count(epoch)
    }
}

impl SessionStore for PgAuthStore {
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
