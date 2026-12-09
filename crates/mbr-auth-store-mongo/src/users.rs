//! `UserDirectory`: `auth_users`.

use mbr_auth_core::session::UserDirectory;
use mbr_auth_core::{Identity, Memberships, StoreError, UserId};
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

    async fn assigned_for(&self, user: &UserId) -> Result<Memberships, StoreError> {
        let Some(doc) = self
            .users
            .find_one(doc! { "_id": user.as_str() })
            .projection(doc! { "assigned": 1 })
            .await
            .map_err(db)?
        else {
            return Ok(Memberships::default());
        };
        match doc.get_str("assigned") {
            Ok(json) => serde_json::from_str(json).map_err(StoreError::serialization),
            Err(mbr_store_mongo::bson::document::ValueAccessError::NotPresent) => {
                Ok(Memberships::default())
            }
            Err(_) => Err(corrupt("auth_users.assigned is not a string")),
        }
    }

    async fn assign_to(&self, user: &UserId, m: &Memberships) -> Result<(), StoreError> {
        // Only an existing user is updated, as in the Postgres store: no upsert.
        let json = serde_json::to_string(m).map_err(StoreError::serialization)?;
        self.users
            .update_one(
                doc! { "_id": user.as_str() },
                doc! { "$set": { "assigned": json, "updated_at": now() } },
            )
            .await
            .map_err(db)?;
        Ok(())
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
