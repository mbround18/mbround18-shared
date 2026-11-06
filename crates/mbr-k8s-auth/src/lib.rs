//! Kubernetes identity for services: read projected service-account tokens and verify peer
//! tokens through the API server's `TokenReview` or the cluster JWKS.
//!
//! See `specs/006-auth/data-model.md` §9.

#![forbid(unsafe_code)]
