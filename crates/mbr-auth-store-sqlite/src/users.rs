//! `UserDirectory`: `auth_users`, cascading to invitations, passkeys and recovery codes on remove.

use mbr_auth_core::session::UserDirectory;
use mbr_auth_core::{Identity, Memberships, StoreError, UserId};
use tracing::Instrument as _;

use crate::SqliteAuthStore;
use crate::error::{map, op_span};
use crate::time::now_ms;

impl SqliteAuthStore {
    async fn upsert_user(&self, identity: &Identity) -> Result<(), StoreError> {
        let user = identity.user_id();
        let json = serde_json::to_string(identity).map_err(StoreError::serialization)?;
        sqlx::query(
            "INSERT INTO auth_users (user_id, identity, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?3) \
             ON CONFLICT (user_id) DO UPDATE \
             SET identity = excluded.identity, updated_at = excluded.updated_at",
        )
        .bind(user.as_str())
        .bind(&json)
        .bind(now_ms())
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(())
    }

    async fn find_user(&self, user: &UserId) -> Result<Option<Identity>, StoreError> {
        let json: Option<String> =
            sqlx::query_scalar("SELECT identity FROM auth_users WHERE user_id = ?1")
                .bind(user.as_str())
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
        json.map(|j| serde_json::from_str(&j).map_err(StoreError::serialization))
            .transpose()
    }

    async fn remove_user(&self, user: &UserId) -> Result<bool, StoreError> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await.map_err(map)?;
        // The invitation goes first: a redemption holding its row finishes before the user is
        // deleted below, and one that comes later finds nothing.
        for sql in [
            "DELETE FROM auth_invitations WHERE user_id = ?1",
            "DELETE FROM auth_passkeys WHERE user_id = ?1",
            "DELETE FROM auth_recovery_codes WHERE user_id = ?1",
        ] {
            sqlx::query(sql)
                .bind(user.as_str())
                .execute(&mut *tx)
                .await
                .map_err(map)?;
        }
        let removed = sqlx::query("DELETE FROM auth_users WHERE user_id = ?1")
            .bind(user.as_str())
            .execute(&mut *tx)
            .await
            .map_err(map)?
            .rows_affected();
        tx.commit().await.map_err(map)?;
        Ok(removed > 0)
    }

    async fn assigned_for(&self, user: &UserId) -> Result<Memberships, StoreError> {
        let json: Option<String> =
            sqlx::query_scalar("SELECT assigned FROM auth_users WHERE user_id = ?1")
                .bind(user.as_str())
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
        json.map_or_else(
            || Ok(Memberships::default()),
            |j| serde_json::from_str(&j).map_err(StoreError::serialization),
        )
    }

    async fn assign_to(&self, user: &UserId, m: &Memberships) -> Result<(), StoreError> {
        let json = serde_json::to_string(m).map_err(StoreError::serialization)?;
        sqlx::query("UPDATE auth_users SET assigned = ?2, updated_at = ?3 WHERE user_id = ?1")
            .bind(user.as_str())
            .bind(&json)
            .bind(now_ms())
            .execute(&self.pool)
            .await
            .map_err(map)?;
        Ok(())
    }
}

impl UserDirectory for SqliteAuthStore {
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

    async fn assigned(&self, user: &UserId) -> Result<Memberships, StoreError> {
        self.assigned_for(user)
            .instrument(op_span!("user_assigned"))
            .await
    }

    async fn assign(&self, user: &UserId, memberships: &Memberships) -> Result<(), StoreError> {
        self.assign_to(user, memberships)
            .instrument(op_span!("user_assign"))
            .await
    }
}
