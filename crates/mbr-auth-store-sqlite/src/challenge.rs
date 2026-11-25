//! `ChallengeStore`: `auth_challenges`.

use std::time::SystemTime;

use mbr_auth_core::challenge::{Challenge, ChallengeKind, ChallengeStore};
use mbr_auth_core::{StoreError, UserId};
use sqlx::FromRow;
use tracing::Instrument as _;

use crate::SqliteAuthStore;
use crate::error::{corrupt, map, op_span};
use crate::time::{from_ms, to_ms};

macro_rules! columns {
    () => {
        "id, kind, user_id, payload, created_at, expires_at"
    };
}

#[derive(FromRow)]
struct Row {
    id: String,
    kind: String,
    user_id: Option<String>,
    payload: String,
    created_at: i64,
    expires_at: i64,
}

fn parse_kind(s: &str) -> Result<ChallengeKind, StoreError> {
    match s {
        "oidc_login" => Ok(ChallengeKind::OidcLogin),
        "passkey_register" => Ok(ChallengeKind::PasskeyRegister),
        "passkey_login" => Ok(ChallengeKind::PasskeyLogin),
        "passkey_approval" => Ok(ChallengeKind::PasskeyApproval),
        "approval_window" => Ok(ChallengeKind::ApprovalWindow),
        other => Err(corrupt(format!("unknown challenge kind {other:?}"))),
    }
}

impl TryFrom<Row> for Challenge {
    type Error = StoreError;

    fn try_from(r: Row) -> Result<Self, StoreError> {
        Ok(Self {
            id: r.id,
            kind: parse_kind(&r.kind)?,
            user_id: r
                .user_id
                .map(|u| u.parse::<UserId>().map_err(StoreError::serialization))
                .transpose()?,
            payload: serde_json::from_str(&r.payload).map_err(StoreError::serialization)?,
            created_at: from_ms(r.created_at),
            expires_at: from_ms(r.expires_at),
        })
    }
}

impl SqliteAuthStore {
    async fn insert_challenge(&self, c: &Challenge) -> Result<(), StoreError> {
        let payload = serde_json::to_string(&c.payload).map_err(StoreError::serialization)?;
        sqlx::query(concat!(
            "INSERT INTO auth_challenges (",
            columns!(),
            ") VALUES (?1, ?2, ?3, ?4, ?5, ?6)"
        ))
        .bind(&c.id)
        .bind(c.kind.as_str())
        .bind(c.user_id.as_ref().map(UserId::as_str))
        .bind(&payload)
        .bind(to_ms(c.created_at))
        .bind(to_ms(c.expires_at))
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(())
    }

    async fn take_challenge(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> Result<Option<Challenge>, StoreError> {
        let row = sqlx::query_as::<_, Row>(concat!(
            "DELETE FROM auth_challenges WHERE id = ?1 AND kind = ?2 RETURNING ",
            columns!(),
            ""
        ))
        .bind(id)
        .bind(kind.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?;
        match row {
            Some(r) if r.expires_at <= to_ms(now) => Ok(None),
            Some(r) => Challenge::try_from(r).map(Some),
            None => Ok(None),
        }
    }

    async fn peek_challenge(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> Result<Option<Challenge>, StoreError> {
        let row = sqlx::query_as::<_, Row>(concat!(
            "SELECT ",
            columns!(),
            " FROM auth_challenges WHERE id = ?1 AND kind = ?2"
        ))
        .bind(id)
        .bind(kind.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?;
        match row {
            Some(r) if r.expires_at <= to_ms(now) => {
                sqlx::query("DELETE FROM auth_challenges WHERE id = ?1 AND expires_at <= ?2")
                    .bind(id)
                    .bind(to_ms(now))
                    .execute(&self.pool)
                    .await
                    .map_err(map)?;
                Ok(None)
            }
            Some(r) => Challenge::try_from(r).map(Some),
            None => Ok(None),
        }
    }

    async fn sweep_challenges(&self, now: SystemTime) -> Result<u64, StoreError> {
        let done = sqlx::query("DELETE FROM auth_challenges WHERE expires_at <= ?1")
            .bind(to_ms(now))
            .execute(&self.pool)
            .await
            .map_err(map)?;
        Ok(done.rows_affected())
    }
}

impl ChallengeStore for SqliteAuthStore {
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

    async fn peek(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> Result<Option<Challenge>, StoreError> {
        self.peek_challenge(id, kind, now)
            .instrument(op_span!("challenge_peek"))
            .await
    }
}
