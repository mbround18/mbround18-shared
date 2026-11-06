//! Where flag values come from.

use std::future::Future;
use std::pin::Pin;

use futures::stream::BoxStream;

use crate::{Partial, Result};

mod env;
mod file;
mod mem;

pub use env::EnvSource;
pub use file::FileSource;
pub use mem::MemSource;

/// One layer of flag values. The store loads every source in order; later sources win per key.
pub trait FlagsSource: Send + Sync + 'static {
    /// Read this source's current values.
    fn load(&self) -> impl Future<Output = Result<Partial>> + Send;

    /// A stream that yields whenever the source may have changed (e.g. a watched file).
    /// `None` (the default) means the source only changes on an explicit `reload()`.
    fn changes(&self) -> Option<BoxStream<'static, ()>> {
        None
    }

    /// Short name for logs and errors: `env`, `file`, `mem`.
    fn name(&self) -> &'static str;
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Object-safe view of a [`FlagsSource`], so the store can hold a mixed list.
pub(crate) trait DynSource: Send + Sync {
    fn load(&self) -> BoxFuture<'_, Result<Partial>>;
    #[cfg_attr(not(feature = "watch"), allow(dead_code))]
    fn changes(&self) -> Option<BoxStream<'static, ()>>;
    fn name(&self) -> &'static str;
}

impl<T: FlagsSource> DynSource for T {
    fn load(&self) -> BoxFuture<'_, Result<Partial>> {
        Box::pin(FlagsSource::load(self))
    }
    fn changes(&self) -> Option<BoxStream<'static, ()>> {
        FlagsSource::changes(self)
    }
    fn name(&self) -> &'static str {
        FlagsSource::name(self)
    }
}

pub(crate) type BoxSource = Box<dyn DynSource>;
