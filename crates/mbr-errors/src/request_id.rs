//! Request-id propagation: a task-local scope so errors converted deep in a handler can carry
//! the id without threading it through every signature.

use std::future::Future;

/// The request id for the current request.
///
/// The server layer (feature 005) inserts it into request extensions, runs the inner service
/// inside [`scope`], and echoes it in the `x-request-id` response header. [`crate::ApiError`]
/// puts it in the body and in the response extensions.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RequestId(pub String);

impl RequestId {
    /// The id as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RequestId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for RequestId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

impl From<&str> for RequestId {
    fn from(id: &str) -> Self {
        Self(id.to_owned())
    }
}

tokio::task_local! {
    static CURRENT: RequestId;
}

/// Run `fut` with `id` as the current request id for everything it awaits (including
/// `tokio::spawn`-free sub-futures; spawned tasks need their own `scope`).
pub async fn scope<F: Future>(id: RequestId, fut: F) -> F::Output {
    CURRENT.scope(id, fut).await
}

/// The request id of the enclosing [`scope`], if any.
#[must_use]
pub fn current() -> Option<RequestId> {
    CURRENT.try_with(Clone::clone).ok()
}
