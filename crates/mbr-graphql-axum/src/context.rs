//! Per-operation request data and the WebSocket `connection_init` hook.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use async_graphql::{Data, Request};
use http::request::Parts;
use mbr_errors::RequestId;

/// Supplies data to resolvers from the HTTP request, once per operation.
///
/// Runs after [`DefaultContext`]. It cannot fail: reject in a tower layer before the handler,
/// or in a resolver guard. It supplies data; it does not authorise.
pub trait RequestContext: Send + Sync + 'static {
    /// Add data from `parts` to `req` (`req.data(...)`).
    fn extend(&self, parts: &Parts, req: Request) -> Request;

    /// The async form, for contexts that must await. Defaults to [`extend`](Self::extend).
    fn extend_async(&self, parts: &Parts, req: Request) -> impl Future<Output = Request> + Send {
        std::future::ready(self.extend(parts, req))
    }
}

/// Inserts the 005 [`RequestId`] when the request carries one (never invented) and a fresh
/// [`RequestCache`].
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultContext;

impl RequestContext for DefaultContext {
    fn extend(&self, parts: &Parts, req: Request) -> Request {
        let req = req.data(RequestCache::default());
        match parts.extensions.get::<RequestId>() {
            Some(id) => req.data(id.clone()),
            None => req,
        }
    }
}

type BoxFut<'a> = Pin<Box<dyn Future<Output = Request> + Send + 'a>>;

trait DynRequestContext: Send + Sync + 'static {
    fn extend_dyn<'a>(&'a self, parts: &'a Parts, req: Request) -> BoxFut<'a>;
}

impl<T: RequestContext> DynRequestContext for T {
    fn extend_dyn<'a>(&'a self, parts: &'a Parts, req: Request) -> BoxFut<'a> {
        Box::pin(self.extend_async(parts, req))
    }
}

/// [`DefaultContext`] followed by the app's contexts, in registration order.
#[derive(Clone, Default)]
pub(crate) struct ContextChain {
    app: Vec<Arc<dyn DynRequestContext>>,
}

impl ContextChain {
    pub(crate) fn push(&mut self, ctx: impl RequestContext) {
        self.app.push(Arc::new(ctx));
    }

    /// Default first, then the app's contexts.
    pub(crate) async fn extend(&self, parts: &Parts, req: Request) -> Request {
        let req = DefaultContext.extend(parts, req);
        self.extend_app(parts, req).await
    }

    /// Only the app's contexts.
    pub(crate) async fn extend_app(&self, parts: &Parts, mut req: Request) -> Request {
        for ctx in &self.app {
            req = ctx.extend_dyn(parts, req).await;
        }
        req
    }
}

/// A per-operation type map for resolvers to share work (`ctx.data::<RequestCache>()?`).
///
/// One per operation: each entry of a batch and each subscription gets a fresh one.
#[derive(Default)]
pub struct RequestCache {
    map: Mutex<HashMap<TypeId, Box<dyn Any + Send>>>,
}

impl std::fmt::Debug for RequestCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let len = self.lock().len();
        f.debug_struct("RequestCache")
            .field("entries", &len)
            .finish()
    }
}

impl RequestCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<TypeId, Box<dyn Any + Send>>> {
        self.map.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A clone of the `T` stored earlier in this operation.
    #[must_use]
    pub fn get<T: Clone + Send + 'static>(&self) -> Option<T> {
        self.lock()
            .get(&TypeId::of::<T>())
            .and_then(|v| v.downcast_ref::<T>())
            .cloned()
    }

    /// Store `value`, replacing any earlier `T`.
    pub fn insert<T: Send + 'static>(&self, value: T) {
        self.lock().insert(TypeId::of::<T>(), Box::new(value));
    }

    /// The stored `T`, or `f()` stored and returned. `f` runs with the cache locked, so it
    /// must not touch the cache itself.
    pub fn get_or_insert_with<T: Clone + Send + 'static>(&self, f: impl FnOnce() -> T) -> T {
        let mut map = self.lock();
        if let Some(v) = map
            .get(&TypeId::of::<T>())
            .and_then(|v| v.downcast_ref::<T>())
        {
            return v.clone();
        }
        let v = f();
        map.insert(TypeId::of::<T>(), Box::new(v.clone()));
        v
    }
}

/// A rejected `connection_init`: the socket closes with code `4403` and `reason`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionInitError {
    /// Sent to the client as the close reason; keep it user-safe.
    pub reason: String,
}

impl ConnectionInitError {
    /// Reject with `reason`.
    #[must_use]
    pub fn forbidden(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for ConnectionInitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for ConnectionInitError {}

/// Checks the WebSocket `connection_init` payload (`{}` when the client sent none).
///
/// `Ok(data)` is merged into every operation on the connection and wins over
/// [`RequestContext`] data of the same type. Implemented for async closures
/// `Fn(serde_json::Value) -> impl Future<Output = Result<Data, ConnectionInitError>>`.
pub trait ConnectionInitHook: Send + Sync + 'static {
    /// Accept (with data) or reject the connection.
    fn on_init(
        &self,
        payload: serde_json::Value,
    ) -> impl Future<Output = Result<Data, ConnectionInitError>> + Send;
}

impl<F, Fut> ConnectionInitHook for F
where
    F: Fn(serde_json::Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Data, ConnectionInitError>> + Send,
{
    fn on_init(
        &self,
        payload: serde_json::Value,
    ) -> impl Future<Output = Result<Data, ConnectionInitError>> + Send {
        self(payload)
    }
}

/// The default hook: accepts every connection with no data.
#[derive(Debug, Clone, Copy, Default)]
pub struct AcceptAll;

impl ConnectionInitHook for AcceptAll {
    fn on_init(
        &self,
        _payload: serde_json::Value,
    ) -> impl Future<Output = Result<Data, ConnectionInitError>> + Send {
        std::future::ready(Ok(Data::default()))
    }
}

type InitFut = Pin<Box<dyn Future<Output = Result<Data, ConnectionInitError>> + Send>>;

pub(crate) trait DynInitHook: Send + Sync + 'static {
    fn on_init_dyn(self: Arc<Self>, payload: serde_json::Value) -> InitFut;
}

impl<T: ConnectionInitHook> DynInitHook for T {
    fn on_init_dyn(self: Arc<Self>, payload: serde_json::Value) -> InitFut {
        Box::pin(async move { self.on_init(payload).await })
    }
}
