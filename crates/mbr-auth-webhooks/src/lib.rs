//! Webhook signature verification: constant-time HMAC-SHA256 checks for GitHub-style and
//! generic `t=,v1=` schemes with a replay window.
//!
//! See `specs/006-auth/data-model.md` §7.

#![forbid(unsafe_code)]
