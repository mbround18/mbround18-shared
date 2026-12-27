//! Conformance suites: the test bodies live here as generic `async fn`s; the macros generate one
//! `#[tokio::test]` per contract row that builds a fresh adapter and calls the body.

#![allow(
    clippy::missing_panics_doc,
    reason = "conformance bodies panic on contract violations by design"
)]

use std::fmt::Debug;

#[cfg(feature = "server")]
pub mod grant_store;
pub mod invitation_store;
pub mod passkey_store;
pub mod provider;
pub mod session_store;

/// Marker returned by [`ResultKind::kind`].
#[derive(Debug, Clone, Copy)]
pub struct ResultTag;
/// Marker returned by [`ValueKind::kind`].
#[derive(Debug, Clone, Copy)]
pub struct ValueTag;

/// Autoref specialisation: picked when a factory returns `Result<Adapter, E>`.
pub trait ResultKind {
    /// Tag.
    #[inline]
    fn kind(&self) -> ResultTag {
        ResultTag
    }
}
impl<S, E> ResultKind for Result<S, E> {}

/// Autoref specialisation: picked when a factory returns the adapter directly.
pub trait ValueKind {
    /// Tag.
    #[inline]
    fn kind(&self) -> ValueTag {
        ValueTag
    }
}
impl<T> ValueKind for &T {}

impl ResultTag {
    /// Unwrap the factory's `Result`.
    pub fn ready<S, E: Debug>(self, r: Result<S, E>) -> S {
        r.unwrap_or_else(|e| panic!("conformance factory failed: {e:?}"))
    }
}

impl ValueTag {
    /// Pass the adapter through.
    #[inline]
    pub const fn ready<S>(self, s: S) -> S {
        s
    }
}

/// Turn a factory's output (`S` or `Result<S, E: Debug>`) into `S`.
#[macro_export]
#[doc(hidden)]
macro_rules! __ready {
    ($e:expr) => {{
        #[allow(unused_imports)]
        use $crate::conformance::{ResultKind as _, ValueKind as _};
        let __v = $e;
        (&__v).kind().ready(__v)
    }};
}

/// A test-only window into what a store persisted (S10 `no_plaintext_token`).
pub trait DebugDump {
    /// Everything the store holds, rendered for inspection.
    fn debug_dump(&self) -> impl Future<Output = String> + Send;
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "the memory store answers synchronously"
)]
impl DebugDump for mbr_auth_core::MemoryAuthStore {
    async fn debug_dump(&self) -> String {
        Self::debug_dump(self)
    }
}

#[cfg(feature = "sqlite")]
impl DebugDump for mbr_auth_store_sqlite::SqliteAuthStore {
    async fn debug_dump(&self) -> String {
        Self::debug_dump(self).await
    }
}

#[cfg(feature = "postgres")]
impl DebugDump for mbr_auth_store_postgres::PgAuthStore {
    async fn debug_dump(&self) -> String {
        Self::debug_dump(self).await
    }
}

#[cfg(feature = "mongo")]
impl DebugDump for mbr_auth_store_mongo::MongoAuthStore {
    async fn debug_dump(&self) -> String {
        Self::debug_dump(self).await
    }
}
