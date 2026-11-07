//! `Idempotency-Key` handling for Axum/Tower services: store the first response, replay it to retries.
#![forbid(unsafe_code)]
