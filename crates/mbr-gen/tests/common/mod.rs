//! The fixed spec every render test uses.
#![allow(dead_code, unreachable_pub)]

use std::collections::BTreeSet;

use mbr_gen::{Capability, Kind, License, MbrSource, ProjectSpec, Versions};
use mbr_toolchain::Version;
use time::macros::date;

pub fn spec(kind: Kind, with: &[Capability]) -> ProjectSpec {
    ProjectSpec {
        name: "roanoke".to_owned(),
        kind,
        with: with.iter().copied().collect::<BTreeSet<_>>(),
        license: License::Mit,
        versions: Versions {
            rust: Version::new(1, 99, 1),
            node: Some(Version::new(26, 13, 0)),
            pnpm: Some(Version::new(12, 4, 2)),
        },
        mbr: MbrSource::Path("/repo".into()),
        date: date!(2026 - 11 - 06),
        pin_toolchain: false,
    }
    .validate()
    .expect("valid spec")
}
