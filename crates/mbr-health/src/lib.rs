//! Health checks for services: a [`HealthCheck`] trait, a registry that classifies checks as
//! hard (fail readiness) or soft (degrade only), per-check timeouts and panic isolation, a
//! [`Readiness`] flag set for startup gating, and (feature `axum`) the standard endpoints.
//!
//! ```
//! use mbr_health::{HealthChecks, Overall, StaticCheck, Status};
//!
//! # tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
//! let checks = HealthChecks::new()
//!     .hard("db", StaticCheck::up("db"))
//!     .soft("cache", StaticCheck::new("cache", Status::down("cold")))
//!     .finish();
//! let report = checks.run().await;
//! assert_eq!(report.overall, Overall::Degraded);
//! assert_eq!((report.status_code(), report.text()), (200, "ok".to_owned()));
//! # });
//! ```
//!
//! Adapters prove their `HealthCheck` implementation with the conformance helper:
//!
//! ```
//! use mbr_health::{StaticCheck, testkit::assert_check_contract};
//!
//! # tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
//! assert_check_contract(&StaticCheck::up("db")).await;
//! # });
//! ```
#![forbid(unsafe_code)]

mod check;
mod readiness;
mod registry;
mod report;
pub mod testkit;

#[cfg(feature = "axum")]
mod axum;

pub use check::{DynHealthCheck, HealthCheck, StaticCheck, Status};
pub use readiness::{Readiness, ReadinessCheck};
pub use registry::{HealthChecks, HealthChecksBuilder};
pub use report::{CheckResult, HealthFormat, Kind, Overall, Report};

#[cfg(feature = "axum")]
pub use axum::health_router;
