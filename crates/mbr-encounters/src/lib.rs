//! Encounters (spec 015, C3): who was met, where and when. Recording is idempotent on
//! `(tenant, context, raw)` (FR-303); times are clamped to the server's clock (FR-304); the
//! 014 idempotency key is [`key`] (FR-305). [`EncounterStore`] answers by person, member and
//! context in a [`Window`] (FR-308), with [`MemEncounterStore`] and, behind `postgres`,
//! `PgEncounterStore`.
//!
//! ```
//! use chrono::Utc;
//! use mbr_codes::ReadPolicy;
//! use mbr_encounters::{NewEncounter, key, prepare};
//! use mbr_tenancy::{ContextRef, EncounterId, TenantId};
//! use uuid::Uuid;
//!
//! let tenant = TenantId(Uuid::from_u128(1));
//! let new = NewEncounter {
//!     raw: Some("299987$AAIW1126$Ada$Lovelace$Acme".into()),
//!     ..NewEncounter::new(ContextRef::new("gathering", "expo-26").unwrap(), Utc::now())
//! };
//! assert!(key(tenant, &new, Uuid::nil()).to_string().starts_with("enc:"));
//! let e = prepare(EncounterId(Uuid::from_u128(2)), tenant, new, &ReadPolicy::default(), None, Utc::now()).unwrap();
//! assert_eq!(e.reading.unwrap().organization.as_deref(), Some("Acme"));
//! ```
#![forbid(unsafe_code)]

mod encounter;
mod error;
mod mem;
mod store;

pub mod conformance;

#[cfg(feature = "people")]
mod capture;
#[cfg(feature = "events")]
mod events;
#[cfg(feature = "metrics")]
mod metrics;
#[cfg(feature = "postgres")]
mod pg;
#[cfg(feature = "wasm")]
pub mod wasm;

pub use encounter::{
    Encounter, EncounterKey, NAME_MAX, NewEncounter, ORGANIZATION_MAX, RAW_MAX, clamp, key, prepare,
};
pub use error::{EncountersError, Result, codes};
pub use mem::MemEncounterStore;
pub use store::{EncounterStore, Recorded, Window, set_ended};

#[cfg(feature = "people")]
pub use capture::{Capture, CaptureRequest};
#[cfg(feature = "events")]
pub use events::{EncounterEvent, RECORDED, UPDATED};
#[cfg(feature = "metrics")]
pub use metrics::{EncounterMetrics, RECORDED_TOTAL, SCAN_TO_SAVED};
#[cfg(all(feature = "postgres", feature = "people"))]
pub use pg::record_pg;
#[cfg(feature = "postgres")]
pub use pg::{MIGRATOR, PgEncounterStore, record_in, relink_in};

/// The [`mbr_tenancy::PersonalData`] kind of encounter records.
pub const KIND: &str = "encounter";

/// Every exported wire type, as one root for `mbr_contract_kit::export_ts`.
#[cfg(feature = "ts")]
pub type Bindings = (NewEncounter, Encounter, Recorded, Window);
