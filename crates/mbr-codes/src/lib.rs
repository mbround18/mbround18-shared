//! Read raw scanner text into a structured [`Reading`] (spec 015, C1).
//!
//! [`read`] is pure and infallible: issuer badges (SEMA/AAPEX 2026), vCard, MECARD and URLs are
//! recognised, and anything else is an empty [`Format::Unknown`] reading whose raw value the
//! caller keeps. A [`ReadPolicy`] puts a context's issuer recognisers first, or turns decoding
//! off for issuers that forbid it. [`reread`] reads stored raw values again when a recogniser
//! ships; [`CodeResolver`] looks codes up at their issuer later.
//!
//! ```
//! use mbr_codes::{Format, read};
//!
//! let r = read("299987$AAIW1126$Michael$Bruno$Acme, Inc.");
//! assert_eq!(r.format, Format::Sema2026);
//! assert_eq!(r.name.as_deref(), Some("Michael Bruno"));
//! assert_eq!(read("opaque").format, Format::Unknown);
//! ```
#![forbid(unsafe_code)]

mod error;
#[cfg(feature = "metrics")]
mod metrics;
mod reading;
pub mod recognise;
mod resolve;
#[cfg(feature = "wasm")]
pub mod wasm;

use serde::{Deserialize, Serialize};

pub use error::{CodesError, Result};
#[cfg(feature = "metrics")]
pub use metrics::{CodeMetrics, READS_TOTAL};
pub use reading::{Format, Reading, clean};
pub use resolve::{CodeId, CodeResolver, MemResolver};

/// The fallback order after a policy's own recognisers.
pub const SNIFF_ORDER: [Format; 4] = [Format::Sema2026, Format::Vcard, Format::Mecard, Format::Url];

/// How a context reads codes (FR-102, FR-110). The default sniffs every format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct ReadPolicy {
    /// Recognisers to try first, in order (an issuer's own formats).
    pub recognisers: Vec<Format>,
    /// `false` for issuers that forbid decoding: nothing is read, the raw value is kept.
    pub decode: bool,
}

impl Default for ReadPolicy {
    fn default() -> Self {
        Self {
            recognisers: Vec::new(),
            decode: true,
        }
    }
}

/// Read `raw` with the default policy. Never fails; unrecognised input gives an empty reading.
#[must_use]
pub fn read(raw: &str) -> Reading {
    read_with(raw, &ReadPolicy::default())
}

/// Read `raw`: the policy's recognisers first, then [`SNIFF_ORDER`].
#[must_use]
pub fn read_with(raw: &str, policy: &ReadPolicy) -> Reading {
    if !policy.decode || raw.trim().is_empty() {
        return Reading::empty(Format::Unknown);
    }
    let mut tried: Vec<Format> = Vec::with_capacity(SNIFF_ORDER.len());
    for format in policy.recognisers.iter().chain(SNIFF_ORDER.iter()).copied() {
        if tried.contains(&format) {
            continue;
        }
        tried.push(format);
        if let Some(reading) = recognise::for_format(format).and_then(|f| f(raw)) {
            return reading.normalised();
        }
    }
    Reading::empty(Format::Unknown)
}

/// Read stored raw values again with today's recognisers (FR-109). Apply each result with the
/// C2 provenance rule: machine sources fill empty fields only.
pub fn reread<'a>(raws: impl IntoIterator<Item = &'a str>, policy: &ReadPolicy) -> Vec<Reading> {
    raws.into_iter().map(|raw| read_with(raw, policy)).collect()
}

/// Every exported wire type, as one root for `mbr_contract_kit::export_ts`.
#[cfg(feature = "ts")]
pub type Bindings = (Reading, Format, ReadPolicy, CodeId);
