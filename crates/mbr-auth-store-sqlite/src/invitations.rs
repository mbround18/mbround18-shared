//! `InvitationStore`: `auth_invitations` (hashes only).

use std::time::SystemTime;

use mbr_auth_core::{Identity, Invitation, InvitationStore, StoreError, TokenHash, UserId};
use tracing::Instrument as _;

use crate::SqliteAuthStore;
use crate::error::{map, op_span};
use crate::time::{now_ms, to_ms};

impl SqliteAuthStore {
    async fn replace_invitation(&self, invitation: &Invitation) -> Result<(), StoreError> {
        let json =
            serde_json::to_string(&invitation.identity).map_err(StoreError::serialization)?;
        sqlx::query(
            "INSERT INTO auth_invitations (user_id, token_hash, identity, created_at, expires_at) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (user_id) DO UPDATE \
             SET token_hash = excluded.token_hash, identity = excluded.identity, \
                 created_at = excluded.created_at, expires_at = excluded.expires_at",
        )
        .bind(invitation.identity.user_id().as_str())
        .bind(invitation.token_hash.as_str())
        .bind(&json)
        .bind(to_ms(invitation.created_at))
        .bind(to_ms(invitation.expires_at))
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(())
    }

    /// The `DELETE` decides a race: only one transaction gets the row. If a later statement
    /// fails, dropping the transaction puts it back.
    async fn redeem_invitation(
        &self,
        hash: &TokenHash,
        now: SystemTime,
    ) -> Result<Option<Identity>, StoreError> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await.map_err(map)?;
        let invited: Option<String> = sqlx::query_scalar(
            "DELETE FROM auth_invitations WHERE token_hash = ?1 AND expires_at > ?2 \
             RETURNING identity",
        )
        .bind(hash.as_str())
        .bind(to_ms(now))
        .fetch_optional(&mut *tx)
        .await
        .map_err(map)?;
        let Some(invited) = invited else {
            return Ok(None);
        };
        let identity: Identity =
            serde_json::from_str(&invited).map_err(StoreError::serialization)?;
        let user = identity.user_id();
        sqlx::query(
            "INSERT INTO auth_users (user_id, identity, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?3) ON CONFLICT (user_id) DO NOTHING",
        )
        .bind(user.as_str())
        .bind(&invited)
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(map)?;
        let known: Option<String> =
            sqlx::query_scalar("SELECT identity FROM auth_users WHERE user_id = ?1")
                .bind(user.as_str())
                .fetch_optional(&mut *tx)
                .await
                .map_err(map)?;
        tx.commit().await.map_err(map)?;
        known
            .map(|j| serde_json::from_str(&j).map_err(StoreError::serialization))
            .transpose()
    }

    async fn withdraw_invitation(&self, user: &UserId) -> Result<bool, StoreError> {
        let done = sqlx::query("DELETE FROM auth_invitations WHERE user_id = ?1")
            .bind(user.as_str())
            .execute(&self.pool)
            .await
            .map_err(map)?;
        Ok(done.rows_affected() > 0)
    }

    async fn sweep_invitations(&self, now: SystemTime) -> Result<u64, StoreError> {
        let done = sqlx::query("DELETE FROM auth_invitations WHERE expires_at <= ?1")
            .bind(to_ms(now))
            .execute(&self.pool)
            .await
            .map_err(map)?;
        Ok(done.rows_affected())
    }
}

impl InvitationStore for SqliteAuthStore {
    async fn replace(&self, invitation: &Invitation) -> Result<(), StoreError> {
        self.replace_invitation(invitation)
            .instrument(op_span!("invitation_replace"))
            .await
    }

    async fn redeem(
        &self,
        hash: &TokenHash,
        now: SystemTime,
    ) -> Result<Option<Identity>, StoreError> {
        self.redeem_invitation(hash, now)
            .instrument(op_span!("invitation_redeem"))
            .await
    }

    async fn withdraw(&self, user: &UserId) -> Result<bool, StoreError> {
        self.withdraw_invitation(user)
            .instrument(op_span!("invitation_withdraw"))
            .await
    }

    async fn sweep(&self, now: SystemTime) -> Result<u64, StoreError> {
        self.sweep_invitations(now)
            .instrument(op_span!("invitation_sweep"))
            .await
    }
}
