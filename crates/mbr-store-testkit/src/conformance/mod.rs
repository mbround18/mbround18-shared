//! Conformance suites: one generic `async fn` per contract row.
//!
//! The macros in the crate root generate one `#[tokio::test]` per row that builds a fresh
//! adapter and calls the body. Each module also exposes a `*_suite(factory)` that runs every row
//! in sequence.

#![allow(
    clippy::missing_panics_doc,
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "conformance bodies panic on contract violations by design"
)]

use std::fmt::Debug;

pub mod blob;
pub mod cache;
pub mod jobs;
pub mod kv;
pub mod presign;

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
