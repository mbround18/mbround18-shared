//! Safe CSV and a sink port for CRMs and other targets (spec 015, C6).
//!
//! - [`csv`]: RFC 4180 with CRLF line endings, product-defined [`Column`]s, and OWASP formula
//!   defusing on every cell, because codes and notes are text an attacker controls (FR-601).
//! - [`ExportSink`]: the delivery port. [`Sinks`] fans a record out to every sink its runtime
//!   `enabled` predicate allows and reports each outcome as a [`Delivery`]; it never fails as
//!   a whole. Feed it from domain events on `JetStream`, never from the capture request (FR-602).
//!
//! ```
//! use mbr_export::{Column, csv};
//!
//! struct Lead { company: String }
//! let cols = [Column::new("company", |l: &Lead| l.company.clone())];
//! let rows = [Lead { company: "=HYPERLINK(1)".into() }, Lead { company: "Acme, Inc.".into() }];
//! assert_eq!(csv::write(&cols, &rows), "company\r\n'=HYPERLINK(1)\r\n\"Acme, Inc.\"\r\n");
//! ```
#![forbid(unsafe_code)]

pub mod csv;
mod error;
mod sink;
#[cfg(feature = "wasm")]
pub mod wasm;

pub use csv::{Column, ColumnSpec};
pub use error::{ExportError, Result};
pub use sink::{Delivery, DeliveryOutcome, ExportSink, FailingSink, MemSink, Sinks};

/// Every exported wire type, as one root for `mbr_contract_kit::export_ts`.
#[cfg(feature = "ts")]
pub type Bindings = (Delivery, DeliveryOutcome);
