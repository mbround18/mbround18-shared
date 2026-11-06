//! The [`HealthCheck`] trait, its object-safe twin and the reference in-memory [`StaticCheck`].

use std::borrow::Cow;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Outcome of one health check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Serving normally.
    Up,
    /// Serving with reduced capability (replica lag, cold cache). Never fails readiness.
    Degraded(Cow<'static, str>),
    /// Cannot serve. Fails readiness when the check is registered as hard.
    Down(Cow<'static, str>),
}

impl Status {
    /// `Degraded` with a short, user-safe reason.
    pub fn degraded(reason: impl Into<Cow<'static, str>>) -> Self {
        Self::Degraded(reason.into())
    }

    /// `Down` with a short, user-safe reason.
    pub fn down(reason: impl Into<Cow<'static, str>>) -> Self {
        Self::Down(reason.into())
    }

    /// `true` only for [`Status::Up`].
    #[must_use]
    pub const fn is_up(&self) -> bool {
        matches!(self, Self::Up)
    }

    /// The reason attached to `Degraded`/`Down`; `None` for `Up`.
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Up => None,
            Self::Degraded(r) | Self::Down(r) => Some(r),
        }
    }

    /// Wire name: `up`, `degraded` or `down`.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Degraded(_) => "degraded",
            Self::Down(_) => "down",
        }
    }
}

/// A unit of health, implemented once per adapter.
///
/// `check()` runs concurrently with other checks and possibly with itself; it must be
/// cancel-safe (the registry drops it on timeout) and must not apply its own timeout.
pub trait HealthCheck: Send + Sync {
    /// Default name; the registry's `.hard(name, ..)` argument overrides it.
    fn name(&self) -> &str;
    /// Probe the dependency and report its [`Status`].
    fn check(&self) -> impl Future<Output = Status> + Send;
}

/// Object-safe form of [`HealthCheck`], implemented for every `HealthCheck` by a blanket impl.
pub trait DynHealthCheck: Send + Sync {
    /// See [`HealthCheck::name`].
    fn name(&self) -> &str;
    /// See [`HealthCheck::check`], boxed.
    fn check_dyn(&self) -> Pin<Box<dyn Future<Output = Status> + Send + '_>>;
}

impl<T: HealthCheck> DynHealthCheck for T {
    fn name(&self) -> &str {
        HealthCheck::name(self)
    }

    fn check_dyn(&self) -> Pin<Box<dyn Future<Output = Status> + Send + '_>> {
        Box::pin(self.check())
    }
}

impl HealthCheck for Arc<dyn DynHealthCheck> {
    fn name(&self) -> &str {
        (**self).name()
    }

    fn check(&self) -> impl Future<Output = Status> + Send {
        (**self).check_dyn()
    }
}

/// A check with a fixed answer: the reference implementation for tests and placeholders.
#[derive(Clone, Debug)]
pub struct StaticCheck {
    name: Cow<'static, str>,
    status: Status,
}

impl StaticCheck {
    /// A check named `name` that always reports `status`.
    pub fn new(name: impl Into<Cow<'static, str>>, status: Status) -> Self {
        Self {
            name: name.into(),
            status,
        }
    }

    /// A check named `name` that is always `Up`.
    pub fn up(name: impl Into<Cow<'static, str>>) -> Self {
        Self::new(name, Status::Up)
    }
}

impl HealthCheck for StaticCheck {
    fn name(&self) -> &str {
        &self.name
    }

    fn check(&self) -> impl Future<Output = Status> + Send {
        std::future::ready(self.status.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_accessors() {
        assert!(Status::Up.is_up());
        assert_eq!(Status::Up.as_str(), "up");
        assert_eq!(Status::Up.reason(), None);
        let d = Status::degraded("slow");
        assert!(!d.is_up());
        assert_eq!(d.as_str(), "degraded");
        assert_eq!(d.reason(), Some("slow"));
        let down = Status::down(String::from("gone"));
        assert_eq!(down.as_str(), "down");
        assert_eq!(down.reason(), Some("gone"));
    }

    #[tokio::test]
    async fn blanket_dyn_impl() {
        let check: Arc<dyn DynHealthCheck> = Arc::new(StaticCheck::new("db", Status::down("x")));
        assert_eq!(DynHealthCheck::name(&*check), "db");
        assert_eq!(check.check_dyn().await, Status::down("x"));
        // `Arc<dyn DynHealthCheck>` is itself a `HealthCheck`, so it can be re-registered.
        assert_eq!(HealthCheck::name(&check), "db");
        assert_eq!(HealthCheck::check(&check).await, Status::down("x"));
    }
}
