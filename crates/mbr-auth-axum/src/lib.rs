//! Axum adapter for `mbr-auth-core`: `__Host-` cookies, the CSRF layer, `Identity` extractors,
//! `/auth/*` routes and one-line store wiring.
//!
//! See `specs/006-auth/data-model.md` §5 and `contracts/http-routes.md`.

#![forbid(unsafe_code)]
