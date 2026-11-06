//! `PasskeyStore`: `auth_passkeys`.

use std::time::SystemTime;

use mbr_auth_core::{CredentialId, PasskeyCredential, PasskeyStore, StoreError, UserId};
use sqlx::FromRow;
use tracing::Instrument as _;

use crate::SqliteAuthStore;
use crate::error::{corrupt, count, map, op_span};
use crate::time::{from_ms, opt_from_ms, opt_ms, to_ms};

macro_rules! columns {
    () => {
        "credential_id, user_id, nickname, public_key, sign_count, counter_supported, transports, \
         backup_eligible, backup_state, aaguid, created_at, last_used_at, cloned_at"
    };
}

#[derive(FromRow)]
struct Row {
    credential_id: Vec<u8>,
    user_id: String,
    nickname: String,
    public_key: String,
    sign_count: i64,
    counter_supported: bool,
    transports: String,
    backup_eligible: bool,
    backup_state: bool,
    aaguid: Option<String>,
    created_at: i64,
    last_used_at: Option<i64>,
    cloned_at: Option<i64>,
}

impl TryFrom<Row> for PasskeyCredential {
    type Error = StoreError;

    fn try_from(r: Row) -> Result<Self, StoreError> {
        Ok(Self {
            credential_id: CredentialId::new(r.credential_id),
            user_id: r
                .user_id
                .parse::<UserId>()
                .map_err(StoreError::serialization)?,
            nickname: r.nickname,
            public_key: serde_json::from_str(&r.public_key).map_err(StoreError::serialization)?,
            sign_count: count(r.sign_count)?,
            counter_supported: r.counter_supported,
            transports: serde_json::from_str(&r.transports).map_err(StoreError::serialization)?,
            backup_eligible: r.backup_eligible,
            backup_state: r.backup_state,
            aaguid: r
                .aaguid
                .map(|a| a.parse::<uuid::Uuid>().map_err(StoreError::serialization))
                .transpose()?,
            created_at: from_ms(r.created_at),
            last_used_at: opt_from_ms(r.last_used_at),
            cloned_at: opt_from_ms(r.cloned_at),
        })
    }
}

fn rows(rows: Vec<Row>) -> Result<Vec<PasskeyCredential>, StoreError> {
    rows.into_iter().map(PasskeyCredential::try_from).collect()
}

impl SqliteAuthStore {
    async fn insert_passkey(&self, c: &PasskeyCredential) -> Result<(), StoreError> {
        let public_key = serde_json::to_string(&c.public_key).map_err(StoreError::serialization)?;
        let transports = serde_json::to_string(&c.transports).map_err(StoreError::serialization)?;
        sqlx::query(concat!(
            "INSERT INTO auth_passkeys (",
            columns!(),
            ") \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"
        ))
        .bind(c.credential_id.as_bytes())
        .bind(c.user_id.as_str())
        .bind(&c.nickname)
        .bind(&public_key)
        .bind(i64::from(c.sign_count))
        .bind(c.counter_supported)
        .bind(&transports)
        .bind(c.backup_eligible)
        .bind(c.backup_state)
        .bind(c.aaguid.map(|a| a.hyphenated().to_string()))
        .bind(to_ms(c.created_at))
        .bind(opt_ms(c.last_used_at))
        .bind(opt_ms(c.cloned_at))
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(())
    }

    async fn passkeys_for_user(&self, user: &UserId) -> Result<Vec<PasskeyCredential>, StoreError> {
        let found = sqlx::query_as::<_, Row>(concat!(
            "SELECT ",
            columns!(),
            " FROM auth_passkeys WHERE user_id = ?1 \
             ORDER BY created_at ASC, credential_id ASC"
        ))
        .bind(user.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(map)?;
        rows(found)
    }

    async fn find_passkey(
        &self,
        id: &CredentialId,
    ) -> Result<Option<PasskeyCredential>, StoreError> {
        sqlx::query_as::<_, Row>(concat!(
            "SELECT ",
            columns!(),
            " FROM auth_passkeys WHERE credential_id = ?1"
        ))
        .bind(id.as_bytes())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?
        .map(PasskeyCredential::try_from)
        .transpose()
    }

    async fn update_passkey_counter(
        &self,
        id: &CredentialId,
        sign_count: u32,
        backup_state: bool,
        used_at: SystemTime,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE auth_passkeys SET sign_count = ?2, backup_state = ?3, last_used_at = ?4 \
             WHERE credential_id = ?1",
        )
        .bind(id.as_bytes())
        .bind(i64::from(sign_count))
        .bind(backup_state)
        .bind(to_ms(used_at))
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(())
    }

    async fn flag_passkey_cloned(
        &self,
        id: &CredentialId,
        at: SystemTime,
    ) -> Result<(), StoreError> {
        sqlx::query("UPDATE auth_passkeys SET cloned_at = ?2 WHERE credential_id = ?1")
            .bind(id.as_bytes())
            .bind(to_ms(at))
            .execute(&self.pool)
            .await
            .map_err(map)?;
        Ok(())
    }

    async fn delete_passkey(&self, user: &UserId, id: &CredentialId) -> Result<bool, StoreError> {
        let done =
            sqlx::query("DELETE FROM auth_passkeys WHERE user_id = ?1 AND credential_id = ?2")
                .bind(user.as_str())
                .bind(id.as_bytes())
                .execute(&self.pool)
                .await
                .map_err(map)?;
        Ok(done.rows_affected() > 0)
    }

    async fn rename_passkey(
        &self,
        user: &UserId,
        id: &CredentialId,
        nickname: &str,
    ) -> Result<bool, StoreError> {
        if nickname.is_empty() {
            return Err(corrupt("nickname must not be empty"));
        }
        let done = sqlx::query(
            "UPDATE auth_passkeys SET nickname = ?3 WHERE user_id = ?1 AND credential_id = ?2",
        )
        .bind(user.as_str())
        .bind(id.as_bytes())
        .bind(nickname)
        .execute(&self.pool)
        .await
        .map_err(map)?;
        Ok(done.rows_affected() > 0)
    }
}

impl PasskeyStore for SqliteAuthStore {
    async fn insert_credential(&self, c: &PasskeyCredential) -> Result<(), StoreError> {
        self.insert_passkey(c)
            .instrument(op_span!("passkey_insert"))
            .await
    }

    async fn credentials_for_user(
        &self,
        user: &UserId,
    ) -> Result<Vec<PasskeyCredential>, StoreError> {
        self.passkeys_for_user(user)
            .instrument(op_span!("passkey_list"))
            .await
    }

    async fn find_by_credential_id(
        &self,
        id: &CredentialId,
    ) -> Result<Option<PasskeyCredential>, StoreError> {
        self.find_passkey(id)
            .instrument(op_span!("passkey_find"))
            .await
    }

    async fn update_sign_count(
        &self,
        id: &CredentialId,
        sign_count: u32,
        backup_state: bool,
        used_at: SystemTime,
    ) -> Result<(), StoreError> {
        self.update_passkey_counter(id, sign_count, backup_state, used_at)
            .instrument(op_span!("passkey_update_sign_count"))
            .await
    }

    async fn flag_cloned(&self, id: &CredentialId, at: SystemTime) -> Result<(), StoreError> {
        self.flag_passkey_cloned(id, at)
            .instrument(op_span!("passkey_flag_cloned"))
            .await
    }

    async fn delete(&self, user: &UserId, id: &CredentialId) -> Result<bool, StoreError> {
        self.delete_passkey(user, id)
            .instrument(op_span!("passkey_delete"))
            .await
    }

    async fn rename(
        &self,
        user: &UserId,
        id: &CredentialId,
        nickname: &str,
    ) -> Result<bool, StoreError> {
        self.rename_passkey(user, id, nickname)
            .instrument(op_span!("passkey_rename"))
            .await
    }
}
