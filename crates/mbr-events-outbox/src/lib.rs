//! Transactional outbox on `mbr-store-postgres`: enqueue an `Envelope` inside your own `sqlx`
//! transaction and relay it to any `Publisher` with `FOR UPDATE SKIP LOCKED`.
//!
//! Part of feature 008 (events); see `specs/008-events/spec.md`.
#![forbid(unsafe_code)]
