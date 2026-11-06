//! Shared helpers: fixture-built release data and a fixed clock.
#![allow(dead_code, unreachable_pub, clippy::unwrap_used, clippy::expect_used)]

use mbr_toolchain::{Clock, Releases, feed::eol};
use time::{Date, OffsetDateTime, macros::date};

pub const TODAY: Date = date!(2026 - 11 - 06);

pub fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

pub fn eol(product: &str) -> Releases {
    eol::normalize(product, &fixture(&format!("eol-{product}.json")), TODAY).unwrap()
}

pub struct At(pub OffsetDateTime);

impl Clock for At {
    fn now(&self) -> OffsetDateTime {
        self.0
    }
}
