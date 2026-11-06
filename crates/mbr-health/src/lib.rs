//! Health checks for services: a [`HealthCheck`] trait, a registry that classifies checks as
//! hard (fail readiness) or soft (degrade only), per-check timeouts and panic isolation, a
//! [`Readiness`] flag set for startup gating, and (feature `axum`) the standard endpoints.
#![forbid(unsafe_code)]
