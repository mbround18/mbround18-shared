//! `UserDirectory`: `auth_users`.

use mbr_auth_core::session::UserDirectory;
use mbr_auth_core::{Identity, StoreError, UserId};
use mbr_store_mongo::bson::doc;
use tracing::Instrument as _;

use crate::MongoAuthStore;
use crate::error::{corrupt, db, op_span};
use crate::time::now;

impl MongoAuthStore {
    async fn upsert_user(&self, identity: &Identity) -> Result<(), StoreError> {
        let user = identity.user_id();
        let json = serde_json::to_string(identity).map_err(StoreError::serialization)?;
        let now = now();
        self.users
            .update_one(
                doc! { "_id": user.as_str() },
                doc! {
                    "$set": { "identity": json, "updated_at": now },
                    "$setOnInsert": { "created_at": now },
                },
            )
            .upsert(true)
            .await
            .map_err(db)?;
        Ok(())
    }

    async fn find_user(&self, user: &UserId) -> Result<Option<Identity>, StoreError> {
        let Some(doc) = self
            .users
            .find_one(doc! { "_id": user.as_str() })
            .await
            .map_err(db)?
        else {
            return Ok(None);
        };
        let json = doc
            .get_str("identity")
            .map_err(|_| corrupt("auth_users.identity is not a string"))?;
        serde_json::from_str(json)
            .map(Some)
            .map_err(StoreError::serialization)
    }

    async fn remove_user(&self, user: &UserId) -> Result<bool, StoreError> {
        // No passkeys or recovery codes live in this store yet, so there is nothing to cascade.
        let done = self
            .users
            .delete_one(doc! { "_id": user.as_str() })
            .await
            .map_err(db)?;
        Ok(done.deleted_count > 0)
    }
}

impl UserDirectory for MongoAuthStore {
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
