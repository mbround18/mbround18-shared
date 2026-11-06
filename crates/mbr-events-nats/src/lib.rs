//! NATS `JetStream` adapter for `mbr-events-core`: TLS-by-default `ConnectionManager`, `NatsBus`
//! publisher and durable pull consumers, `ensure_stream`, KV leases and switches.
//!
//! Part of feature 008 (events); see `specs/008-events/spec.md`.
#![forbid(unsafe_code)]
