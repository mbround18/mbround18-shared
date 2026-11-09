//! [`NewEncounter`], [`Encounter`], [`EncounterKey`] and the pure rules: [`clamp`], [`key`],
//! [`prepare`] (FR-301 to FR-305).

use std::fmt;

use chrono::{DateTime, Utc};
use mbr_codes::{ReadPolicy, Reading, read_with};
use mbr_tenancy::text::{check_cap, clean_capped};
use mbr_tenancy::{ContextRef, EncounterId, MemberId, PersonId, TenantId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{EncountersError, Result};

/// Longest raw value, in characters after trimming (FR-301).
pub const RAW_MAX: usize = 2000;
/// Longest typed name (the C2 cap).
pub const NAME_MAX: usize = 200;
/// Longest typed organisation (the C2 cap).
pub const ORGANIZATION_MAX: usize = 200;

/// What a client sends to record an encounter: the 014 outbox payload (FR-306).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct NewEncounter {
    /// Where it happened.
    pub context: ContextRef,
    /// The scanned value, kept as read (surrounding whitespace aside).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub raw: Option<String>,
    /// A typed name, for the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    /// A typed organisation, for the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub organization: Option<String>,
    /// When it happened, by the client's clock; clamped to the server's (FR-304).
    pub occurred_at: DateTime<Utc>,
    /// When it ended (sign-in/sign-out products); never before `occurred_at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended_at: Option<DateTime<Utc>>,
}

fn trimmed(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|r| !r.is_empty())
}

fn invalid(field: &'static str, reason: impl Into<String>) -> EncountersError {
    EncountersError::Invalid {
        field,
        reason: reason.into(),
    }
}

impl NewEncounter {
    /// Nothing but where and when; set `raw`, `name` or `organization` before recording.
    #[must_use]
    pub const fn new(context: ContextRef, occurred_at: DateTime<Utc>) -> Self {
        Self {
            context,
            raw: None,
            name: None,
            organization: None,
            occurred_at,
            ended_at: None,
        }
    }

    /// The raw value without surrounding whitespace; `None` when blank.
    #[must_use]
    pub fn raw(&self) -> Option<&str> {
        trimmed(self.raw.as_deref())
    }

    /// Check FR-301 and FR-302: a valid context; caps; a raw value, a name or an
    /// organisation; `ended_at >= occurred_at`.
    ///
    /// # Errors
    /// [`EncountersError::Invalid`] naming the field (`encounter` when nothing identifies
    /// anyone).
    pub fn validate(&self) -> Result<()> {
        self.context.validate()?;
        check_cap("raw", self.raw(), RAW_MAX)?;
        let name = clean_capped("name", self.name.as_deref(), NAME_MAX)?;
        let org = clean_capped(
            "organization",
            self.organization.as_deref(),
            ORGANIZATION_MAX,
        )?;
        if self.raw().is_none() && name.is_none() && org.is_none() {
            return Err(invalid(
                "encounter",
                "needs a raw value, a name or an organization",
            ));
        }
        if self.ended_at.is_some_and(|e| e < self.occurred_at) {
            return Err(invalid("ended_at", "is before occurred_at"));
        }
        Ok(())
    }
}

/// `occurred_at`, but never later than `now` (FR-304).
#[must_use]
pub fn clamp(occurred_at: DateTime<Utc>, now: DateTime<Utc>) -> DateTime<Utc> {
    occurred_at.min(now)
}

/// An encounter as stored (FR-301).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Encounter {
    /// Its id.
    pub id: EncounterId,
    /// The owning tenant.
    pub tenant: TenantId,
    /// Where it happened.
    pub context: ContextRef,
    /// The scanned value, trimmed.
    pub raw: Option<String>,
    /// What the raw value said when it was recorded.
    pub reading: Option<Reading>,
    /// Who was met (C2).
    pub person: Option<PersonId>,
    /// When it happened, clamped (FR-304).
    pub occurred_at: DateTime<Utc>,
    /// When it ended.
    pub ended_at: Option<DateTime<Utc>>,
    /// The member who recorded it.
    pub recorded_by: Option<MemberId>,
    /// When the server stored it.
    pub created_at: DateTime<Utc>,
    /// Last change.
    pub updated_at: DateTime<Utc>,
}

/// An encounter's 014 idempotency key (FR-305): the natural key when there is a raw value,
/// else the client's UUID v7.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EncounterKey {
    /// `(tenant, context, raw)`.
    Raw {
        /// The tenant.
        tenant: TenantId,
        /// Where.
        context: ContextRef,
        /// The trimmed raw value.
        raw: String,
    },
    /// A typed encounter's client-generated id.
    Client(Uuid),
}

impl fmt::Display for EncounterKey {
    /// `enc:<tenant>:<kind>:<id>:<sha256(raw) hex>` or `enc:client:<uuid>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Raw {
                tenant,
                context,
                raw,
            } => write!(
                f,
                "enc:{tenant}:{}:{}:{}",
                context.kind,
                context.id,
                hex::encode(Sha256::digest(raw.as_bytes()))
            ),
            Self::Client(id) => write!(f, "enc:client:{id}"),
        }
    }
}

/// The idempotency key for recording `new` (FR-305).
#[must_use]
pub fn key(tenant: TenantId, new: &NewEncounter, client_id: Uuid) -> EncounterKey {
    new.raw()
        .map_or(EncounterKey::Client(client_id), |raw| EncounterKey::Raw {
            tenant,
            context: new.context.clone(),
            raw: raw.to_owned(),
        })
}

/// Validate `new` and build the [`Encounter`] to store: the raw value trimmed and read with
/// `policy`, times clamped to `now`, no person yet.
///
/// # Errors
/// As [`NewEncounter::validate`].
pub fn prepare(
    id: EncounterId,
    tenant: TenantId,
    new: NewEncounter,
    policy: &ReadPolicy,
    recorded_by: Option<MemberId>,
    now: DateTime<Utc>,
) -> Result<Encounter> {
    new.validate()?;
    let raw = new.raw().map(str::to_owned);
    let reading = raw.as_deref().map(|r| read_with(r, policy));
    Ok(Encounter {
        id,
        tenant,
        context: new.context,
        raw,
        reading,
        person: None,
        occurred_at: clamp(new.occurred_at, now),
        ended_at: new.ended_at.map(|e| clamp(e, now)),
        recorded_by,
        created_at: now,
        updated_at: now,
    })
}
