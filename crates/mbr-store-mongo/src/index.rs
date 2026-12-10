//! [`IndexSpec`]: a named index definition that `ensure_indexes` can re-apply safely.

use std::time::Duration;

use mongodb::IndexModel;
use mongodb::bson::Document;
use mongodb::options::IndexOptions;

/// One named index on one collection.
///
/// Names make reconciliation idempotent: MongoDB treats `createIndexes` with an identical
/// definition as a no-op and rejects a different definition under the same name, which
/// [`classify`](crate::classify) reports as `Config`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub struct IndexSpec {
    /// Collection the index belongs to.
    pub collection: String,
    /// Index name (`<field>_1` by convention).
    pub name: String,
    /// Key document, e.g. `doc! { "email": 1 }`.
    pub keys: Document,
    /// Enforce uniqueness.
    pub unique: bool,
    /// Skip documents missing the keyed fields.
    pub sparse: bool,
    /// TTL: documents expire this long after the keyed date field (`Duration::ZERO` expires at
    /// the field's value).
    pub expire_after: Option<Duration>,
    /// Only index documents matching this filter.
    pub partial_filter: Option<Document>,
}

impl IndexSpec {
    /// A plain index named `name` on `collection`.
    pub fn new(collection: impl Into<String>, name: impl Into<String>, keys: Document) -> Self {
        Self {
            collection: collection.into(),
            name: name.into(),
            keys,
            unique: false,
            sparse: false,
            expire_after: None,
            partial_filter: None,
        }
    }

    /// Mark the index unique.
    pub const fn unique(mut self) -> Self {
        self.unique = true;
        self
    }

    /// Mark the index sparse.
    pub const fn sparse(mut self) -> Self {
        self.sparse = true;
        self
    }

    /// Make this a TTL index.
    pub const fn expire_after(mut self, after: Duration) -> Self {
        self.expire_after = Some(after);
        self
    }

    /// Restrict the index to documents matching `filter`.
    pub fn partial_filter(mut self, filter: Document) -> Self {
        self.partial_filter = Some(filter);
        self
    }

    /// The driver model for `createIndexes`.
    #[must_use]
    pub fn model(&self) -> IndexModel {
        let mut opts = IndexOptions::builder().name(self.name.clone()).build();
        if self.unique {
            opts.unique = Some(true);
        }
        if self.sparse {
            opts.sparse = Some(true);
        }
        opts.expire_after = self.expire_after;
        opts.partial_filter_expression
            .clone_from(&self.partial_filter);
        IndexModel::builder()
            .keys(self.keys.clone())
            .options(opts)
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mongodb::bson::doc;

    #[test]
    fn model_carries_every_option() {
        let spec = IndexSpec::new("c", "expires_at_ttl", doc! { "expires_at": 1 })
            .unique()
            .sparse()
            .expire_after(Duration::ZERO)
            .partial_filter(doc! { "kind": "a" });
        let model = spec.model();
        let opts = model.options.expect("options");
        assert_eq!(opts.name.as_deref(), Some("expires_at_ttl"));
        assert_eq!(opts.unique, Some(true));
        assert_eq!(opts.sparse, Some(true));
        assert_eq!(opts.expire_after, Some(Duration::ZERO));
        assert_eq!(opts.partial_filter_expression, Some(doc! { "kind": "a" }));
        assert_eq!(model.keys, doc! { "expires_at": 1 });
    }
}
