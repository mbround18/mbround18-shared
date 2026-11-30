//! Gatherings and places for encounter capture (spec 015, C4).
//!
//! A [`Gathering`] has an IANA zone and [`OpeningHours`] written in local time. [`on_now`] is
//! pure: give it the clock value and it returns every gathering open then, correct across DST.
//!
//! - In a spring-forward gap a bound moves to the first valid instant after it.
//! - In a fall-back fold a start takes the earlier instant and an end the later one, so an
//!   interval never shrinks.
//! - [`select_now`] picks a context only when exactly one gathering is open.
//! - [`GatheringStore`] with [`MemGatheringStore`]; `PgGatheringStore` behind `postgres`.
//!
//! ```
//! use chrono::{NaiveDate, TimeZone, Utc};
//! use mbr_gatherings::{Gathering, Interval, OpeningHours, format_local, select_now};
//! use mbr_tenancy::{GatheringId, TenantId};
//! use uuid::Uuid;
//!
//! let day = NaiveDate::from_ymd_opt(2026, 11, 3).unwrap();
//! let hours = OpeningHours::new(vec![
//!     Interval::new(day.and_hms_opt(9, 0, 0).unwrap(), day.and_hms_opt(17, 0, 0).unwrap())?,
//! ])?;
//! let sema = Gathering::new(
//!     GatheringId(Uuid::from_u128(1)),
//!     TenantId(Uuid::from_u128(2)),
//!     "SEMA 2026",
//!     "America/Los_Angeles",
//!     hours,
//! )?;
//! let now = Utc.with_ymd_and_hms(2026, 11, 3, 18, 0, 0).unwrap(); // 10:00 PST
//! let shows = [sema];
//! assert_eq!(select_now(&shows, now).map(|g| g.name.as_str()), Some("SEMA 2026"));
//! assert_eq!(format_local(now, &shows[0].tz), "2026-11-03 10:00:00");
//! # Ok::<(), mbr_gatherings::GatheringsError>(())
//! ```
#![forbid(unsafe_code)]

mod error;
mod gathering;
mod hours;
mod store;
mod tz;
#[cfg(feature = "wasm")]
pub mod wasm;

#[cfg(feature = "postgres")]
mod pg;

pub use error::{GatheringsError, Result};
pub use gathering::{Gathering, Place, format_local, on_now, parse_tz, select_now};
pub use hours::{Interval, OpeningHours};
pub use store::{GatheringStore, MemGatheringStore};
pub use tz::Tz;

#[cfg(feature = "postgres")]
pub use pg::{MIGRATOR, PgGatheringStore};

/// Every exported wire type, as one root for `mbr_contract_kit::export_ts`.
#[cfg(feature = "ts")]
pub type Bindings = (Interval, OpeningHours, Gathering, Place);
