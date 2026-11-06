//! axum glue (feature `axum`): one snapshot per request, shared by layers, handlers and
//! GraphQL operations.

use std::ops::Deref;
use std::sync::Arc;
use std::task::{Context, Poll};

use ::axum::extract::{FromRef, FromRequestParts};
use ::axum::response::{IntoResponse, Response};
use http::StatusCode;
use http::request::Parts;

use crate::{FlagStore, FlagsError};

/// The flags snapshot taken for this request. [`FlagsLayer`] inserts it into request
/// extensions; it is also an extractor that needs no state (500 [`FlagsError::NoStore`] when
/// the layer did not run).
pub struct FlagsSnapshot<F>(pub Arc<F>);

impl<F> Clone for FlagsSnapshot<F> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<F> Deref for FlagsSnapshot<F> {
    type Target = F;
    fn deref(&self) -> &F {
        &self.0
    }
}

impl<F: std::fmt::Debug> std::fmt::Debug for FlagsSnapshot<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("FlagsSnapshot").field(&self.0).finish()
    }
}

impl<F: Send + Sync + 'static, S: Send + Sync> FromRequestParts<S> for FlagsSnapshot<F> {
    type Rejection = FlagsError;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(
            parts
                .extensions
                .get::<Self>()
                .cloned()
                .ok_or(FlagsError::NoStore),
        )
    }
}

/// Extractor for handlers whose state holds the store (`Arc<FlagStore<F>>: FromRef<S>`).
///
/// Reuses the request's [`FlagsSnapshot`] when [`FlagsLayer`] ran, else snapshots once and
/// records it so later extractors in the same request agree.
pub struct Flags<F>(pub Arc<F>);

impl<F> Deref for Flags<F> {
    type Target = F;
    fn deref(&self) -> &F {
        &self.0
    }
}

impl<F, S> FromRequestParts<S> for Flags<F>
where
    F: crate::Flags,
    S: Send + Sync,
    Arc<FlagStore<F>>: FromRef<S>,
{
    type Rejection = FlagsError;

    fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        let snap = if let Some(s) = parts.extensions.get::<FlagsSnapshot<F>>() {
            Arc::clone(&s.0)
        } else {
            let snap = Arc::<FlagStore<F>>::from_ref(state).snapshot();
            parts.extensions.insert(FlagsSnapshot(Arc::clone(&snap)));
            snap
        };
        std::future::ready(Ok(Self(snap)))
    }
}

impl IntoResponse for FlagsError {
    fn into_response(self) -> Response {
        let kind = self.kind();
        tracing::error!(target: "mbr_flags", status = 500_u16, error.kind = kind, error = %self, "flags extractor failed");
        (StatusCode::INTERNAL_SERVER_ERROR, "internal error").into_response()
    }
}

/// Tower layer inserting [`FlagsSnapshot<F>`] into every request's extensions.
pub struct FlagsLayer<F: crate::Flags> {
    store: Arc<FlagStore<F>>,
}

impl<F: crate::Flags> FlagsLayer<F> {
    /// Snapshot `store` once per request.
    #[must_use]
    pub const fn new(store: Arc<FlagStore<F>>) -> Self {
        Self { store }
    }
}

impl<F: crate::Flags> Clone for FlagsLayer<F> {
    fn clone(&self) -> Self {
        Self {
            store: Arc::clone(&self.store),
        }
    }
}

impl<F: crate::Flags, Svc> tower::Layer<Svc> for FlagsLayer<F> {
    type Service = FlagsService<F, Svc>;
    fn layer(&self, inner: Svc) -> Self::Service {
        FlagsService {
            store: Arc::clone(&self.store),
            inner,
        }
    }
}

/// The service produced by [`FlagsLayer`].
pub struct FlagsService<F: crate::Flags, Svc> {
    store: Arc<FlagStore<F>>,
    inner: Svc,
}

impl<F: crate::Flags, Svc: Clone> Clone for FlagsService<F, Svc> {
    fn clone(&self) -> Self {
        Self {
            store: Arc::clone(&self.store),
            inner: self.inner.clone(),
        }
    }
}

impl<F: crate::Flags, Svc, B> tower::Service<http::Request<B>> for FlagsService<F, Svc>
where
    Svc: tower::Service<http::Request<B>>,
{
    type Response = Svc::Response;
    type Error = Svc::Error;
    type Future = Svc::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut req: http::Request<B>) -> Self::Future {
        req.extensions_mut()
            .insert(FlagsSnapshot(self.store.snapshot()));
        self.inner.call(req)
    }
}
