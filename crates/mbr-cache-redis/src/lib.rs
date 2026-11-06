//! Cache port with Redis adapter: namespaced keys, TTL get/set, get_or_compute with a lock, exclusive locks and FIFO queues.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`.
#![forbid(unsafe_code)]
