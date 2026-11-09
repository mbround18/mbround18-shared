//! [`Gathering`], [`Place`] and the pure "what is on now" queries (FR-401..FR-403).

use chrono::{DateTime, NaiveDateTime, Utc};
use chrono_tz::Tz;
use mbr_codes::ReadPolicy;
use mbr_tenancy::text::clean_capped;
use mbr_tenancy::{GatheringId, PlaceId, TenantId};
use serde::{Deserialize, Serialize};

use crate::{GatheringsError, OpeningHours, Result};

/// Resolve an IANA zone name (`America/Los_Angeles`, `UTC`); names are case-sensitive.
///
/// # Errors
/// `Invalid` on `tz` when the name is not in the compiled-in tz database.
pub fn parse_tz(name: &str) -> Result<Tz> {
    name.parse::<Tz>()
        .map_err(|_| GatheringsError::invalid("tz", format!("unknown IANA time zone {name:?}")))
}

fn required(field: &'static str, value: &str, max: usize) -> Result<String> {
    clean_capped(field, Some(value), max)?
        .ok_or_else(|| GatheringsError::invalid(field, "required"))
}

fn check_text(field: &'static str, value: &str, max: usize) -> Result<()> {
    if required(field, value, max)? == value {
        Ok(())
    } else {
        Err(GatheringsError::invalid(field, "not normalised"))
    }
}

/// A show, conference or event with local opening hours (FR-401).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Gathering {
    /// Its id.
    pub id: GatheringId,
    /// The owning tenant.
    pub tenant: TenantId,
    /// 1 to 200 characters, whitespace collapsed.
    pub name: String,
    /// IANA time zone the hours are written in.
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub tz: Tz,
    /// When it is open, in local time.
    pub hours: OpeningHours,
    /// Where it happens.
    pub place: Option<PlaceId>,
    /// The badge issuer for codes read here (`CodeId::issuer`), 1 to 200 characters.
    pub issuer: Option<String>,
    /// How codes are read here (FR-102, FR-110).
    pub read_policy: ReadPolicy,
}

impl Gathering {
    /// A checked gathering with no place or issuer and the default read policy.
    ///
    /// # Errors
    /// `Invalid` when the name is empty or over 200 characters, or `tz` is not an IANA name.
    pub fn new(
        id: GatheringId,
        tenant: TenantId,
        name: &str,
        tz: &str,
        hours: OpeningHours,
    ) -> Result<Self> {
        Ok(Self {
            id,
            tenant,
            name: required("name", name, 200)?,
            tz: parse_tz(tz)?,
            hours,
            place: None,
            issuer: None,
            read_policy: ReadPolicy::default(),
        })
    }

    /// Set the place.
    #[must_use]
    pub const fn with_place(mut self, place: PlaceId) -> Self {
        self.place = Some(place);
        self
    }

    /// Set the badge issuer.
    ///
    /// # Errors
    /// `Invalid` when it is empty or over 200 characters.
    pub fn with_issuer(mut self, issuer: &str) -> Result<Self> {
        self.issuer = Some(required("issuer", issuer, 200)?);
        Ok(self)
    }

    /// Set the read policy.
    #[must_use]
    pub fn with_read_policy(mut self, policy: ReadPolicy) -> Self {
        self.read_policy = policy;
        self
    }

    /// Re-check a value built by hand or read back from a store.
    ///
    /// # Errors
    /// `Invalid` naming the first broken rule.
    pub fn validate(&self) -> Result<()> {
        check_text("name", &self.name, 200)?;
        if let Some(i) = &self.issuer {
            check_text("issuer", i, 200)?;
        }
        OpeningHours::new(self.hours.intervals().to_vec()).map(drop)
    }

    /// Whether the opening hours contain `now`, correct across DST (FR-402).
    #[must_use]
    pub fn is_open(&self, now: DateTime<Utc>) -> bool {
        self.hours.contains(self.tz, now)
    }

    /// `t` as wall-clock time in the gathering's zone.
    #[must_use]
    pub fn local(&self, t: DateTime<Utc>) -> NaiveDateTime {
        t.with_timezone(&self.tz).naive_local()
    }
}

/// A venue, used for its zone when a context is a place rather than a gathering (FR-403).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Place {
    /// Its id.
    pub id: PlaceId,
    /// The owning tenant.
    pub tenant: TenantId,
    /// 1 to 200 characters, whitespace collapsed.
    pub name: String,
    /// Up to 400 characters.
    pub address: Option<String>,
    /// `(latitude, longitude)` in degrees: latitude in -90..=90, longitude in -180..=180.
    pub coords: Option<(f64, f64)>,
    /// IANA time zone.
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub tz: Tz,
}

impl Place {
    /// A checked place.
    ///
    /// # Errors
    /// `Invalid` when the name is empty or over 200 characters, the address is over 400, the
    /// coordinates are out of range, or `tz` is not an IANA name.
    pub fn new(
        id: PlaceId,
        tenant: TenantId,
        name: &str,
        address: Option<&str>,
        coords: Option<(f64, f64)>,
        tz: &str,
    ) -> Result<Self> {
        check_coords(coords)?;
        Ok(Self {
            id,
            tenant,
            name: required("name", name, 200)?,
            address: clean_capped("address", address, 400)?,
            coords,
            tz: parse_tz(tz)?,
        })
    }

    /// Re-check a value built by hand or read back from a store.
    ///
    /// # Errors
    /// `Invalid` naming the first broken rule.
    pub fn validate(&self) -> Result<()> {
        check_text("name", &self.name, 200)?;
        if let Some(a) = &self.address {
            check_text("address", a, 400)?;
        }
        check_coords(self.coords)
    }
}

fn check_coords(coords: Option<(f64, f64)>) -> Result<()> {
    match coords {
        Some((lat, _)) if !(-90.0..=90.0).contains(&lat) => Err(GatheringsError::invalid(
            "coords",
            "latitude must be in -90..=90",
        )),
        Some((_, lon)) if !(-180.0..=180.0).contains(&lon) => Err(GatheringsError::invalid(
            "coords",
            "longitude must be in -180..=180",
        )),
        _ => Ok(()),
    }
}

/// Every gathering open at `now`, in input order (FR-402). Pure: the clock is the caller's.
#[must_use]
pub fn on_now(gatherings: &[Gathering], now: DateTime<Utc>) -> Vec<&Gathering> {
    gatherings.iter().filter(|g| g.is_open(now)).collect()
}

/// The gathering open at `now` when exactly one is; `None` when none or several are.
#[must_use]
pub fn select_now(gatherings: &[Gathering], now: DateTime<Utc>) -> Option<&Gathering> {
    let mut open = gatherings.iter().filter(|g| g.is_open(now));
    match (open.next(), open.next()) {
        (Some(g), None) => Some(g),
        _ => None,
    }
}

/// `t` as `YYYY-MM-DD HH:MM:SS` wall-clock time in `tz`.
#[must_use]
pub fn format_local(t: DateTime<Utc>, tz: Tz) -> String {
    t.with_timezone(&tz).format("%Y-%m-%d %H:%M:%S").to_string()
}
