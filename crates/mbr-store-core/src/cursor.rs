//! Keyset paging: an opaque `Cursor`, a clamped `Limit` and the `Page` they produce.
//!
//! `Cursor` is `base64url(0x01 || json(keyset))` (research R8): opaque to clients, readable by
//! developers, and tamper-safe because authorisation is applied to the query, not the cursor.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{Result, StoreError};

const VERSION: u8 = 0x01;

/// The sort columns of one row; the last element must be a unique tiebreaker such as `id`.
pub trait Keyset: Serialize + DeserializeOwned + Send + Sync + 'static {}
impl<T: Serialize + DeserializeOwned + Send + Sync + 'static> Keyset for T {}

/// Opaque position in a keyset-ordered listing.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Cursor(String);

impl Cursor {
    /// Encode a keyset as a cursor.
    ///
    /// # Panics
    /// If the keyset cannot be serialised to JSON, which only happens for types with non-string
    /// map keys; use a tuple or a struct of scalars.
    #[must_use]
    pub fn encode<K: Keyset>(keyset: &K) -> Self {
        let mut bytes = vec![VERSION];
        #[allow(
            clippy::expect_used,
            reason = "documented panic: keysets are tuples/structs of scalars"
        )]
        serde_json::to_writer(&mut bytes, keyset).expect("keyset is JSON-serialisable");
        Self(URL_SAFE_NO_PAD.encode(bytes))
    }

    /// Decode the cursor into a keyset.
    ///
    /// # Errors
    /// [`StoreError::InvalidCursor`] on bad base64, unknown version byte, malformed JSON or a
    /// keyset type that does not match.
    pub fn decode<K: Keyset>(&self) -> Result<K> {
        let bytes = URL_SAFE_NO_PAD
            .decode(&self.0)
            .map_err(|_| StoreError::InvalidCursor)?;
        match bytes.split_first() {
            Some((&VERSION, json)) => {
                serde_json::from_slice(json).map_err(|_| StoreError::InvalidCursor)
            }
            _ => Err(StoreError::InvalidCursor),
        }
    }

    /// Wrap a client-supplied string; validity is only known once `decode` runs.
    pub fn from_raw(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    /// The encoded form, safe to put in a URL or JSON body.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A page size clamped to `1..=max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    /// Rows the caller gets back.
    pub value: u32,
}

impl Limit {
    /// `requested` or `default`, clamped into `1..=max`.
    #[must_use]
    pub const fn clamp(requested: Option<u32>, default: u32, max: u32) -> Self {
        let want = match requested {
            Some(v) => v,
            None => default,
        };
        let max = if max == 0 { 1 } else { max };
        Self {
            value: if want == 0 {
                1
            } else if want > max {
                max
            } else {
                want
            },
        }
    }

    /// Rows an adapter should fetch (`value + 1`) to learn whether a next page exists.
    #[must_use]
    pub const fn fetch_count(self) -> u32 {
        self.value.saturating_add(1)
    }

    /// `value` as `usize`.
    #[must_use]
    pub const fn as_usize(self) -> usize {
        self.value as usize
    }

    /// `value` as `i64`, the type Postgres `LIMIT` binds take.
    #[must_use]
    pub const fn as_i64(self) -> i64 {
        self.value as i64
    }
}

/// One page of results.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Page<T> {
    /// At most `limit` items in keyset order.
    pub items: Vec<T>,
    /// Present when a further page exists.
    pub next_cursor: Option<Cursor>,
}

impl<T> Page<T> {
    /// Build a page from rows fetched with [`Limit::fetch_count`]: keeps `limit` rows and derives
    /// `next_cursor` from the last kept row when an extra row proved there is more.
    #[must_use]
    pub fn from_rows<K: Keyset>(
        mut rows: Vec<T>,
        limit: Limit,
        keyset_of: impl Fn(&T) -> K,
    ) -> Self {
        let keep = limit.as_usize();
        let has_more = rows.len() > keep;
        rows.truncate(keep);
        let next_cursor = if has_more {
            rows.last().map(|last| Cursor::encode(&keyset_of(last)))
        } else {
            None
        };
        Self {
            items: rows,
            next_cursor,
        }
    }

    /// An empty page.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            items: Vec::new(),
            next_cursor: None,
        }
    }

    /// Map every item, keeping the cursor.
    #[must_use]
    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            next_cursor: self.next_cursor,
        }
    }
}
