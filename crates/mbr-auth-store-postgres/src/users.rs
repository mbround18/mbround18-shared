//! `UserDirectory`: `auth_users`, cascading to passkeys and recovery codes on remove.

use mbr_auth_core::session::UserDirectory;
use mbr_auth_core::{Identity, StoreError, UserId};
use sqlx::types::Json;
use tracing::Instrument as _;

use crate::PgAuthStore;
use crate::error::{map, op_span};

impl PgAuthStore {
    async fn upsert_user(&self, identity: &Identity) -> Result<(), StoreError> {
        let user = identity.user_id();
        sqlx::query(
            "INSERT INTO auth_users (user_id, identity, created_at, updated_at) \
             VALUES ($1, $2, now(), now()) \
             ON CONFLICT (user_id) DO UPDATE \
             SET identity = excluded.identity, updated_at = now()",
        )
        .bind(user.as_str())
        .bind(Json(identity))
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(())
    }

    async fn find_user(&self, user: &UserId) -> Result<Option<Identity>, StoreError> {
        let found: Option<Json<Identity>> =
            sqlx::query_scalar("SELECT identity FROM auth_users WHERE user_id = $1")
                .bind(user.as_str())
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
        Ok(found.map(|j| j.0))
    }

    async fn remove_user(&self, user: &UserId) -> Result<bool, StoreError> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        for sql in [
            "DELETE FROM auth_passkeys WHERE user_id = $1",
            "DELETE FROM auth_recovery_codes WHERE user_id = $1",
        ] {
            sqlx::query(sql)
                .bind(user.as_str())
                .execute(&mut *tx)
                .await
                .map_err(map)?;
        }
        let removed = sqlx::query("DELETE FROM auth_users WHERE user_id = $1")
            .bind(user.as_str())
            .execute(&mut *tx)
            .await
            .map_err(map)?
            .rows_affected();
        tx.commit().await.map_err(map)?;
        Ok(removed > 0)
    }
}

impl UserDirectory for PgAuthStore {
    async fn upsert(&self, identity: &Identity) -> Result<(), StoreError> {
        self.upsert_user(identity)
            .instrument(op_span!("user_upsert"))
            .await
    }

    async fn find(&self, user: &UserId) -> Result<Option<Identity>, StoreError> {
        self.find_user(user).instrument(op_span!("user_find")).await
    }

    async fn remove(&self, user: &UserId) -> Result<bool, StoreError> {
        self.remove_user(user)
            .instrument(op_span!("user_remove"))
            .await
    }
}
