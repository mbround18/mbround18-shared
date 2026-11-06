//! Conformance suites and deterministic helpers for `mbr-events` adapters: `publisher_suite`,
//! `subscriber_suite`, `consumer_loop_suite`, `outbox_suite`, `ScriptedHandler`, `ReplayLog`.
//!
//! Part of feature 008 (events); see `specs/008-events/spec.md`. Test helpers fail loudly on
//! purpose, so `unwrap`/`expect`/`panic!` are allowed here.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
