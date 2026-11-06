//! `RecoveryCodeStore`: `auth_recovery_codes` (hashes only).

use std::time::SystemTime;

use mbr_auth_core::{RecoveryCodeStore, StoreError, TokenHash, UserId};
use tracing::Instrument as _;

use crate::SqliteAuthStore;
use crate::error::{count, map, op_span};
use crate::time::to_ms;

impl SqliteAuthStore {
    async fn replace_codes(
        &self,
        user: &UserId,
        hashes: &[TokenHash],
        now: SystemTime,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await.map_err(map)?;
        sqlx::query("DELETE FROM auth_recovery_codes WHERE user_id = ?1")
            .bind(user.as_str())
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        for hash in hashes {
            sqlx::query(
                "INSERT INTO auth_recovery_codes (code_hash, user_id, created_at) VALUES (?1, ?2, ?3)",
            )
            .bind(hash.as_str())
            .bind(user.as_str())
            .bind(to_ms(now))
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        }
        tx.commit().await.map_err(map)
    }

    async fn consume_code(
        &self,
        hash: &TokenHash,
        now: SystemTime,
    ) -> Result<Option<UserId>, StoreError> {
        let user: Option<String> = sqlx::query_scalar(
            "UPDATE auth_recovery_codes SET used_at = ?2 \
             WHERE code_hash = ?1 AND used_at IS NULL RETURNING user_id",
        )
        .bind(hash.as_str())
        .bind(to_ms(now))
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?;
        user.map(|u| u.parse::<UserId>().map_err(StoreError::serialization))
            .transpose()
    }

    async fn count_unused(&self, user: &UserId) -> Result<u32, StoreError> {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM auth_recovery_codes WHERE user_id = ?1 AND used_at IS NULL",
        )
        .bind(user.as_str())
        .fetch_one(&self.pool)
        .await
        .map_err(map)?;
        count(n)
    }
}

impl RecoveryCodeStore for SqliteAuthStore {
    async fn replace_all(
        &self,
        user: &UserId,
        hashes: &[TokenHash],
        now: SystemTime,
    ) -> Result<(), StoreError> {
        self.replace_codes(user, hashes, now)
            .instrument(op_span!("recovery_replace_all"))
            .await
    }

    async fn consume(
        &self,
        hash: &TokenHash,
        now: SystemTime,
    ) -> Result<Option<UserId>, StoreError> {
        self.consume_code(hash, now)
            .instrument(op_span!("recovery_consume"))
            .await
    }

    async fn unused_count(&self, user: &UserId) -> Result<u32, StoreError> {
        self.count_unused(user)
            .instrument(op_span!("recovery_unused_count"))
            .await
    }
}
