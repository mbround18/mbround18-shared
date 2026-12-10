//! [`MongoKv`]: the [`KvStore`] port over `{_id, value, expires_at}` documents.

use std::fmt;
use std::marker::PhantomData;

use chrono::{DateTime, Utc};
use futures::TryStreamExt as _;
use mbr_store_core::{Cursor, KvEntry, KvStore, Limit, Page, Result};
use mbr_testkit::{Clock, SystemClock};
use mongodb::Collection;
use mongodb::bson::{Document, doc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tracing::Instrument as _;

use crate::{IndexSpec, ResultExt as _};

/// Name of the TTL index [`MongoKv::ttl_index`] defines.
pub const KV_TTL_INDEX: &str = "expires_at_ttl";

/// Stored shape. `expires_at` is a BSON date so the TTL monitor can act on it.
#[derive(Debug, Serialize, Deserialize)]
struct KvDoc<V> {
    #[serde(rename = "_id")]
    key: String,
    value: V,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "opt_bson_datetime"
    )]
    expires_at: Option<DateTime<Utc>>,
}

/// `Option<DateTime<Utc>>` as an optional BSON date (bson 3 dropped the
/// `chrono_datetime_as_bson_datetime_optional` helper).
mod opt_bson_datetime {
    use chrono::{DateTime, Utc};
    use mongodb::bson;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[allow(
        clippy::ref_option,
        reason = "serde `with` hands serializers a reference"
    )]
    pub(super) fn serialize<S: Serializer>(
        v: &Option<DateTime<Utc>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        v.map(bson::DateTime::from_chrono).serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<DateTime<Utc>>, D::Error> {
        Ok(Option::<bson::DateTime>::deserialize(d)?.map(bson::DateTime::to_chrono))
    }
}

/// Key/value store over one collection.
///
/// Expiry is enforced on read against the injected clock (so tests can advance time) and in the
/// background by the TTL index (so storage is reclaimed). Keys sort by binary comparison, which
/// matches the in-memory adapter.
pub struct MongoKv<V: Send + Sync, C: Clock = SystemClock> {
    coll: Collection<KvDoc<V>>,
    clock: C,
    _value: PhantomData<fn() -> V>,
}

impl<V: Send + Sync, C: Clock + Clone> Clone for MongoKv<V, C> {
    fn clone(&self) -> Self {
        Self {
            coll: self.coll.clone_with_type(),
            clock: self.clock.clone(),
            _value: PhantomData,
        }
    }
}

impl<V: Send + Sync, C: Clock> fmt::Debug for MongoKv<V, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MongoKv")
            .field("collection", &self.coll.name())
            .finish_non_exhaustive()
    }
}

impl<V> MongoKv<V, SystemClock>
where
    V: Serialize + DeserializeOwned + Send + Sync,
{
    /// A store over `coll` using the system clock.
    #[must_use]
    pub fn new<T: Send + Sync>(coll: &Collection<T>) -> Self {
        Self::with_clock(coll, SystemClock)
    }
}

impl<V, C> MongoKv<V, C>
where
    V: Serialize + DeserializeOwned + Send + Sync,
    C: Clock,
{
    /// A store over `coll` with an injected clock.
    #[must_use]
    pub fn with_clock<T: Send + Sync>(coll: &Collection<T>, clock: C) -> Self {
        Self {
            coll: coll.clone_with_type(),
            clock,
            _value: PhantomData,
        }
    }

    /// The TTL index this store relies on, for [`MongoStores::ensure_indexes`](crate::MongoStores::ensure_indexes).
    pub fn ttl_index(collection: &str) -> IndexSpec {
        IndexSpec::new(collection, KV_TTL_INDEX, doc! { "expires_at": 1 })
            .expire_after(std::time::Duration::ZERO)
    }

    /// Create the TTL index on this store's collection (idempotent).
    ///
    /// # Errors
    /// Transport errors classified.
    pub async fn ensure_indexes(&self) -> Result<()> {
        self.coll
            .clone_with_type::<Document>()
            .create_index(Self::ttl_index(self.coll.name()).model())
            .await
            .classify()
            .map(drop)
    }

    /// The collection name.
    #[must_use]
    pub fn collection_name(&self) -> &str {
        self.coll.name()
    }

    fn now(&self) -> DateTime<Utc> {
        DateTime::<Utc>::from(self.clock.now())
    }

    /// Documents that are unexpired at `now`.
    fn live(now: DateTime<Utc>) -> Document {
        doc! { "$or": [
            { "expires_at": null },
            { "expires_at": { "$gt": mongodb::bson::DateTime::from_chrono(now) } },
        ] }
    }

    fn entry(d: KvDoc<V>) -> KvEntry<V> {
        KvEntry {
            key: d.key,
            value: d.value,
            expires_at: d.expires_at,
        }
    }
}

/// Escape `prefix` for use inside `^…` in a `$regex`.
fn regex_prefix(prefix: &str) -> String {
    let mut out = String::with_capacity(prefix.len() + 1);
    out.push('^');
    for ch in prefix.chars() {
        if !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '/' || ch == '-') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

impl<V, C> KvStore for MongoKv<V, C>
where
    V: Serialize + DeserializeOwned + Send + Sync,
    C: Clock,
{
    type Value = V;

    async fn get(&self, key: &str) -> Result<Option<KvEntry<V>>> {
        let span = tracing::info_span!(
            "db.kv.get",
            db.system = "mongodb",
            db.operation = "find",
            db.collection.name = %self.coll.name()
        );
        let mut filter = Self::live(self.now());
        filter.insert("_id", key);
        async { self.coll.find_one(filter).await }
            .instrument(span)
            .await
            .classify()
            .map(|d| d.map(Self::entry))
    }

    async fn put(&self, key: &str, value: V, ttl: Option<std::time::Duration>) -> Result<()> {
        let span = tracing::info_span!(
            "db.kv.put",
            db.system = "mongodb",
            db.operation = "replace",
            db.collection.name = %self.coll.name()
        );
        let expires_at = ttl.map(|ttl| self.now() + ttl);
        let d = KvDoc {
            key: key.to_owned(),
            value,
            expires_at,
        };
        async {
            self.coll
                .replace_one(doc! { "_id": key }, &d)
                .upsert(true)
                .await
        }
        .instrument(span)
        .await
        .classify()
        .map(drop)
    }

    async fn delete(&self, key: &str) -> Result<bool> {
        let span = tracing::info_span!(
            "db.kv.delete",
            db.system = "mongodb",
            db.operation = "findAndModify",
            db.collection.name = %self.coll.name()
        );
        let now = self.now();
        let removed = async { self.coll.find_one_and_delete(doc! { "_id": key }).await }
            .instrument(span)
            .await
            .classify()?;
        Ok(removed.is_some_and(|d| d.expires_at.is_none_or(|t| t > now)))
    }

    async fn list_prefix(
        &self,
        prefix: &str,
        limit: Limit,
        cursor: Option<Cursor>,
    ) -> Result<Page<KvEntry<V>>> {
        let after: Option<String> = cursor.map(|c| c.decode()).transpose()?;
        let span = tracing::info_span!(
            "db.kv.list_prefix",
            db.system = "mongodb",
            db.operation = "find",
            db.collection.name = %self.coll.name()
        );
        let mut id = doc! { "$regex": regex_prefix(prefix) };
        if let Some(after) = after {
            id.insert("$gt", after);
        }
        let mut filter = Self::live(self.now());
        filter.insert("_id", id);
        let rows: Vec<KvEntry<V>> = async {
            self.coll
                .find(filter)
                .sort(doc! { "_id": 1 })
                .limit(i64::from(limit.fetch_count()))
                .await?
                .map_ok(Self::entry)
                .try_collect()
                .await
        }
        .instrument(span)
        .await
        .classify()?;
        Ok(Page::from_rows(rows, limit, |e| e.key.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regex_prefix_escapes_metacharacters() {
        assert_eq!(regex_prefix("p/"), "^p/");
        assert_eq!(regex_prefix("a.b*"), "^a\\.b\\*");
        assert_eq!(regex_prefix(""), "^");
    }
}
