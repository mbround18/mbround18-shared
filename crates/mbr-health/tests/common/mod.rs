//! Test-local checks shared by the integration tests.
#![allow(dead_code, unreachable_pub)]

use std::future::Future;

use mbr_health::{HealthCheck, Status};

/// Never resolves; exercises the registry timeout.
pub struct PendingCheck;

impl HealthCheck for PendingCheck {
    fn name(&self) -> &'static str {
        "pending"
    }

    fn check(&self) -> impl Future<Output = Status> + Send {
        std::future::pending()
    }
}

/// Panics when polled; exercises panic isolation.
pub struct PanicCheck;

impl HealthCheck for PanicCheck {
    fn name(&self) -> &'static str {
        "panic"
    }

    fn check(&self) -> impl Future<Output = Status> + Send {
        std::future::poll_fn(|_| panic!("health check exploded"))
    }
}

/// Reports an empty name; violates the contract.
pub struct NamelessCheck;

impl HealthCheck for NamelessCheck {
    fn name(&self) -> &'static str {
        ""
    }

    fn check(&self) -> impl Future<Output = Status> + Send {
        std::future::ready(Status::Up)
    }
}
