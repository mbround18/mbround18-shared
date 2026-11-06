//! Transport-agnostic events core: the `Event`/`Envelope` contract, the `Publisher` and
//! `Subscriber` ports, the `ConsumerLoop` and (behind `mem`) an in-memory bus.
//!
//! Part of feature 008 (events); see `specs/008-events/spec.md`.
#![forbid(unsafe_code)]
