//! One WASM module for `@mbround18/capture` (spec 015, R9).
//!
//! wasm-bindgen exports from a dependency end up in the final module only when that
//! dependency is linked into the cdylib. This crate links the six capture crates, built with
//! their `wasm` feature, so the browser loads one module instead of six, each with its own
//! copy of serde and the allocator. It adds no code of its own.
//!
//! | Export | From |
//! |---|---|
//! | `read`, `readWith` | `mbr-codes` |
//! | `createPerson`, `fillPerson` | `mbr-people` |
//! | `encounterKey`, `validateEncounter` | `mbr-encounters` |
//! | `onNow`, `formatLocal` | `mbr-gatherings` |
//! | `normaliseTags` | `mbr-annotations` |
//! | `csvCell` | `mbr-export` |
#![forbid(unsafe_code)]

pub use mbr_annotations::wasm as annotations;
pub use mbr_codes::wasm as codes;
pub use mbr_encounters::wasm as encounters;
pub use mbr_export::wasm as export;
pub use mbr_gatherings::wasm as gatherings;
pub use mbr_people::wasm as people;
