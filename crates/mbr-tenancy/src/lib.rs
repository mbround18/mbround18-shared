//! Tenancy and privacy for the encounter-capture capabilities (spec 015, C7), and the
//! reference ids they share.
//!
//! - [`TenantId`], [`PersonId`], [`ContextRef`], [`SubjectRef`] and friends: the vocabulary
//!   every capability uses to point at another without depending on its crate (SC-007).
//! - [`authorize`]: viewers read, members capture and edit, owners do everything (FR-701).
//! - [`Privacy`] runs per-person export and delete, and retention purge, over every store that
//!   implements [`PersonalData`] (FR-702).
//! - [`TenantStore`] with [`MemTenantStore`]; `PgTenantStore` behind `postgres`.
//!
//! ```
//! use mbr_tenancy::{Action, ContextRef, Role, authorize};
//!
//! assert!(authorize(Role::Member, Action::Capture).is_ok());
//! assert!(authorize(Role::Member, Action::BulkExport).is_err());
//! let ctx = ContextRef::new("gathering", "sema-2026").unwrap();
//! assert_eq!(ctx.to_string(), "gathering:sema-2026");
//! ```
#![forbid(unsafe_code)]

mod error;
mod ids;
mod privacy;
mod role;
mod store;
pub mod text;

#[cfg(feature = "postgres")]
mod pg;

pub use error::{Result, TenancyError, codes};
pub use ids::{
    ContextRef, EncounterId, GatheringId, MemberId, PersonId, PlaceId, SubjectRef, TenantId,
};
pub use privacy::{BoxFuture, Counts, PersonExport, PersonalData, Privacy, RetentionPolicy};
pub use role::{Action, Role, authorize};
pub use store::{MemTenantStore, Member, Tenant, TenantStore};

#[cfg(feature = "postgres")]
pub use pg::{MIGRATOR, PgTenantStore};

/// Every exported wire type, as one root for `mbr_contract_kit::export_ts`.
#[cfg(feature = "ts")]
pub type Bindings = (
    TenantId,
    PersonId,
    ContextRef,
    SubjectRef,
    Role,
    Action,
    RetentionPolicy,
    Tenant,
    Member,
);
