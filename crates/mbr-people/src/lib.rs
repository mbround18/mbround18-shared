//! People met at encounters (spec 015, C2): per-field provenance where typed beats read
//! (FR-201, FR-202), strong-key merge suggestions a member confirms (FR-203), and a
//! tenant-scoped [`PersonStore`] with [`MemPersonStore`] and, behind `postgres`, `PgPersonStore`.
//!
//! ```
//! use chrono::Utc;
//! use mbr_codes::read;
//! use mbr_people::{Person, PersonInput, Source};
//! use mbr_tenancy::{PersonId, TenantId};
//! use uuid::Uuid;
//!
//! let reading = read("299987$AAIW1126$Michael$Bruno$Acme");
//! let typed = PersonInput { name: Some("Mike Bruno".into()), ..PersonInput::default() };
//! let p = Person::create(
//!     PersonId(Uuid::from_u128(1)), TenantId(Uuid::from_u128(2)),
//!     typed, Some((&reading, Some("sema2026"))), Utc::now(),
//! ).unwrap();
//! assert_eq!(p.name.unwrap().source, Source::Typed);
//! assert_eq!(p.organization.unwrap().value, "Acme");
//! ```
#![forbid(unsafe_code)]

mod error;
mod mem;
mod merge;
mod person;
mod store;

#[cfg(feature = "postgres")]
mod pg;
#[cfg(feature = "wasm")]
pub mod wasm;

pub use error::{PeopleError, Result, codes};
pub use mem::MemPersonStore;
pub use merge::{MergeReason, MergeSuggestion, merge, suggest_merges};
pub use person::{
    EMAIL_MAX, FieldValue, NAME_MAX, ORGANIZATION_MAX, PHONE_MAX, Person, PersonInput, Source,
};
pub use store::{PersonStore, suggestions};

#[cfg(feature = "postgres")]
pub use pg::{MIGRATOR, PgPersonStore, find_by_code_in, get_in, insert_in, update_in};

/// Every exported wire type, as one root for `mbr_contract_kit::export_ts`.
#[cfg(feature = "ts")]
pub type Bindings = (
    Source,
    FieldValue,
    PersonInput,
    Person,
    MergeReason,
    MergeSuggestion,
);
