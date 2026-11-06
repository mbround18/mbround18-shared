//! What runs a parsed command: the CLI's own `run` function.

use std::future::Future;

use crate::Output;

/// What a handler returns. An `Err` becomes an `isError` result with its `Display` text.
pub type HandlerResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

/// Runs a parsed CLI, writing to `out`.
///
/// Implemented for every `async fn(C, &mut Output) -> HandlerResult` (and any `Fn` returning
/// a `Send` future that borrows `out`), and for [`sync_handler`]. Implement it by hand for a
/// handler that carries state.
pub trait Handler<C>: Send + Sync + 'static {
    /// Runs `cli`.
    fn run(&self, cli: C, out: &mut Output) -> impl Future<Output = HandlerResult> + Send;
}

/// `Fn(C, &'a mut Output) -> Fut` with the future named, so [`Handler`] can be implemented
/// for `async fn` items whose future borrows `out` (stable Rust cannot yet require an
/// `AsyncFn`'s future to be `Send`).
pub trait HandlerFn<'a, C>: Fn(C, &'a mut Output) -> Self::Fut {
    /// The future the function returns.
    type Fut: Future<Output = HandlerResult> + Send + 'a;
}

impl<'a, C, F, Fut> HandlerFn<'a, C> for F
where
    F: Fn(C, &'a mut Output) -> Fut,
    Fut: Future<Output = HandlerResult> + Send + 'a,
{
    type Fut = Fut;
}

impl<C, F> Handler<C> for F
where
    F: for<'a> HandlerFn<'a, C> + Send + Sync + 'static,
{
    fn run(&self, cli: C, out: &mut Output) -> impl Future<Output = HandlerResult> + Send {
        self(cli, out)
    }
}

/// A synchronous handler; see [`sync_handler`].
#[derive(Debug, Clone, Copy)]
pub struct SyncHandler<F>(F);

/// Wraps `f(cli, out) -> HandlerResult` as a [`Handler`].
pub const fn sync_handler<C, F>(f: F) -> SyncHandler<F>
where
    F: Fn(C, &mut Output) -> HandlerResult + Send + Sync + 'static,
{
    SyncHandler(f)
}

impl<C, F> Handler<C> for SyncHandler<F>
where
    F: Fn(C, &mut Output) -> HandlerResult + Send + Sync + 'static,
{
    fn run(&self, cli: C, out: &mut Output) -> impl Future<Output = HandlerResult> + Send {
        std::future::ready((self.0)(cli, out))
    }
}
