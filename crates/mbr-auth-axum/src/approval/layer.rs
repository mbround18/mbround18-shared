//! [`ApprovalLayer`]: the Tower form of `#[require_approval]`.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::response::Response;
use http::Request;
use mbr_auth_core::{AuthError, Requirement};
use tower::{Layer, Service};

use super::{ApprovalSpec, check};
use crate::state::AuthState;

/// Require passkey approval before the inner service runs.
///
/// ```ignore
/// Router::new()
///     .route("/deploy", post(deploy))
///     .route_layer(
///         ApprovalLayer::new(auth.clone(), ApprovalSpec::per_request())?
///             .requiring(Requirement::role("deployer"))
///             .named("/deploy"),
///     );
/// ```
///
/// Put role or group checks in [`Self::requiring`] (or in an outer `RequireLayer`) so a caller
/// who fails them never gets a challenge.
#[derive(Clone, Debug)]
pub struct ApprovalLayer {
    state: AuthState,
    spec: Arc<ApprovalSpec>,
    requirement: Option<Arc<Requirement>>,
    label: Arc<str>,
}

impl ApprovalLayer {
    /// Approve requests through `state`'s passkeys, per `spec`.
    ///
    /// # Errors
    /// [`AuthError::Config`] when `spec` is out of limits (see [`ApprovalSpec::validate`]) or
    /// `state` has no passkeys configured.
    pub fn new(state: AuthState, spec: ApprovalSpec) -> Result<Self, AuthError> {
        spec.validate()?;
        if !state.has_passkeys() {
            return Err(AuthError::Config(
                "passkey approval needs passkeys: call AuthStateBuilder::passkeys(..)".to_owned(),
            ));
        }
        Ok(Self {
            state,
            spec: Arc::new(spec),
            requirement: None,
            label: Arc::from("-"),
        })
    }

    /// Check `requirement` after authentication and before issuing a challenge.
    #[must_use]
    pub fn requiring(mut self, requirement: Requirement) -> Self {
        self.requirement = Some(Arc::new(requirement));
        self
    }

    /// Label the route for audit events and log it in the startup audit.
    #[must_use]
    pub fn named(mut self, label: &str) -> Self {
        crate::audit::log_approval(label, self.requirement.as_deref(), &self.spec);
        self.label = Arc::from(label);
        self
    }
}

impl<S> Layer<S> for ApprovalLayer {
    type Service = ApprovalService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        ApprovalService {
            inner,
            layer: self.clone(),
        }
    }
}

/// The service [`ApprovalLayer`] produces.
#[derive(Clone, Debug)]
pub struct ApprovalService<S> {
    inner: S,
    layer: ApprovalLayer,
}

impl<S> Service<Request<Body>> for ApprovalService<S>
where
    S: Service<Request<Body>, Response = Response, Error = Infallible> + Clone + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response, Infallible>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<Body>) -> Self::Future {
        let mut inner = self.inner.clone();
        std::mem::swap(&mut self.inner, &mut inner);
        let layer = self.layer.clone();
        Box::pin(async move {
            match check(
                &layer.state,
                &layer.spec,
                layer.requirement.as_deref(),
                &layer.label,
                req,
            )
            .await
            {
                Ok(req) => inner.call(req).await,
                Err(response) => Ok(response),
            }
        })
    }
}
