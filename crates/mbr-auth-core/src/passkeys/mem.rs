//! `PasskeyStore` and `RecoveryCodeStore` for `MemoryAuthStore`.

use std::time::SystemTime;

use crate::error::StoreError;
use crate::identity::UserId;
use crate::passkeys::{CredentialId, PasskeyCredential, PasskeyStore};
use crate::recovery::RecoveryCodeStore;
use crate::session::mem::{MemoryAuthStore, RecoveryRow};
use crate::token::TokenHash;

impl PasskeyStore for MemoryAuthStore {
    async fn insert_credential(&self, c: &PasskeyCredential) -> Result<(), StoreError> {
        let mut s = self.lock();
        if s.credentials.contains_key(&c.credential_id) {
            return Err(StoreError::Conflict);
        }
        s.credentials.insert(c.credential_id.clone(), c.clone());
        Ok(())
    }

    async fn credentials_for_user(
        &self,
        user: &UserId,
    ) -> Result<Vec<PasskeyCredential>, StoreError> {
        let mut out: Vec<PasskeyCredential> = self
            .lock()
            .credentials
            .values()
            .filter(|c| &c.user_id == user)
            .cloned()
            .collect();
        out.sort_by_key(|c| c.created_at);
        Ok(out)
    }

    async fn find_by_credential_id(
        &self,
        id: &CredentialId,
    ) -> Result<Option<PasskeyCredential>, StoreError> {
        Ok(self.lock().credentials.get(id).cloned())
    }

    async fn update_sign_count(
        &self,
        id: &CredentialId,
        sign_count: u32,
        backup_state: bool,
        used_at: SystemTime,
    ) -> Result<(), StoreError> {
        if let Some(c) = self.lock().credentials.get_mut(id) {
            c.sign_count = sign_count;
            c.backup_state = backup_state;
            c.last_used_at = Some(used_at);
        }
        Ok(())
    }

    async fn flag_cloned(&self, id: &CredentialId, at: SystemTime) -> Result<(), StoreError> {
        if let Some(c) = self.lock().credentials.get_mut(id) {
            c.cloned_at = Some(at);
        }
        Ok(())
    }

    async fn delete(&self, user: &UserId, id: &CredentialId) -> Result<bool, StoreError> {
        let mut s = self.lock();
        let owned = s.credentials.get(id).is_some_and(|c| &c.user_id == user);
        if owned {
            s.credentials.remove(id);
        }
        Ok(owned)
    }

    async fn rename(
        &self,
        user: &UserId,
        id: &CredentialId,
        nickname: &str,
    ) -> Result<bool, StoreError> {
        let mut s = self.lock();
        match s.credentials.get_mut(id) {
            Some(c) if &c.user_id == user => {
                nickname.clone_into(&mut c.nickname);
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

impl RecoveryCodeStore for MemoryAuthStore {
    async fn replace_all(
        &self,
        user: &UserId,
        hashes: &[TokenHash],
        _now: SystemTime,
    ) -> Result<(), StoreError> {
        let mut s = self.lock();
        s.recovery.retain(|_, r| &r.user_id != user);
        for h in hashes {
            s.recovery.insert(
                h.clone(),
                RecoveryRow {
                    user_id: user.clone(),
                    used_at: None,
                },
            );
        }
        Ok(())
    }

    async fn consume(
        &self,
        hash: &TokenHash,
        now: SystemTime,
    ) -> Result<Option<UserId>, StoreError> {
        let mut s = self.lock();
        match s.recovery.get_mut(hash) {
            Some(row) if row.used_at.is_none() => {
                row.used_at = Some(now);
                Ok(Some(row.user_id.clone()))
            }
            _ => Ok(None),
        }
    }

    async fn unused_count(&self, user: &UserId) -> Result<u32, StoreError> {
        let n = self
            .lock()
            .recovery
            .values()
            .filter(|r| &r.user_id == user && r.used_at.is_none())
            .count();
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }
}
