//! The [`EncounterStore`] port, [`Recorded`] and [`Window`] (FR-303, FR-308).

use std::future::Future;

use chrono::{DateTime, Utc};
use mbr_tenancy::{ContextRef, EncounterId, MemberId, PersonId, TenantId};
use serde::{Deserialize, Serialize};

use crate::{Encounter, EncountersError, Result, clamp};

/// The result of recording: the stored encounter and whether it already existed (the 014
/// `Created` shape). A repeat changes nothing and emits no event (FR-303, FR-307).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Recorded {
    /// The new encounter, or the existing one on a repeat.
    pub encounter: Encounter,
    /// `true` when nothing new was stored.
    pub again: bool,
}

/// A half-open time window `[from, to)` on `occurred_at`; an open end is unbounded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Window {
    /// Inclusive start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub from: Option<DateTime<Utc>>,
    /// Exclusive end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub to: Option<DateTime<Utc>>,
}

impl Window {
    /// All time.
    pub const ALL: Self = Self {
        from: None,
        to: None,
    };

    /// `[from, to)`.
    #[must_use]
    pub const fn between(from: DateTime<Utc>, to: DateTime<Utc>) -> Self {
        Self {
            from: Some(from),
            to: Some(to),
        }
    }

    /// Whether `t` falls inside.
    #[must_use]
    pub fn contains(&self, t: DateTime<Utc>) -> bool {
        self.from.is_none_or(|f| t >= f) && self.to.is_none_or(|e| t < e)
    }
}

/// Set or clear `ended_at` as a human edit: clamped to `now`, never before `occurred_at`.
///
/// # Errors
/// `Invalid` (`ended_at`) when it would end before it began.
pub fn set_ended(
    e: &mut Encounter,
    ended_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Result<()> {
    let ended_at = ended_at.map(|t| clamp(t, now));
    if ended_at.is_some_and(|t| t < e.occurred_at) {
        return Err(EncountersError::Invalid {
            field: "ended_at",
            reason: "is before occurred_at".into(),
        });
    }
    e.ended_at = ended_at;
    e.updated_at = now;
    Ok(())
}

/// Tenant-scoped encounter storage (FR-303, FR-308). Lists are ordered by
/// `(occurred_at, id)`.
pub trait EncounterStore: Send + Sync {
    /// Store `e`, or return the existing encounter with `again: true` when its
    /// `(tenant, context, raw)` or its id is already stored. A repeat changes nothing.
    fn record(&self, e: Encounter) -> impl Future<Output = Result<Recorded>> + Send;
    /// The encounter, if it exists in this tenant.
    fn get(
        &self,
        tenant: TenantId,
        id: EncounterId,
    ) -> impl Future<Output = Result<Option<Encounter>>> + Send;
    /// Set or clear `ended_at` (see [`set_ended`]); returns the updated encounter.
    fn set_ended(
        &self,
        tenant: TenantId,
        id: EncounterId,
        ended_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Encounter>> + Send;
    /// Encounters with `person` inside `window`.
    fn by_person(
        &self,
        tenant: TenantId,
        person: PersonId,
        window: Window,
    ) -> impl Future<Output = Result<Vec<Encounter>>> + Send;
    /// Encounters recorded by `member` inside `window`.
    fn by_member(
        &self,
        tenant: TenantId,
        member: MemberId,
        window: Window,
    ) -> impl Future<Output = Result<Vec<Encounter>>> + Send;
    /// Encounters in `context` inside `window`.
    fn by_context(
        &self,
        tenant: TenantId,
        context: &ContextRef,
        window: Window,
    ) -> impl Future<Output = Result<Vec<Encounter>>> + Send;
    /// Point the encounter at another person, or at none; returns the updated encounter.
    fn relink(
        &self,
        tenant: TenantId,
        id: EncounterId,
        person: Option<PersonId>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Encounter>> + Send;
}

/// A shared store is a store, so one adapter can back `Capture` and `Privacy` at once.
impl<T: EncounterStore + ?Sized> EncounterStore for std::sync::Arc<T> {
    fn record(&self, e: Encounter) -> impl Future<Output = Result<Recorded>> + Send {
        (**self).record(e)
    }
    fn get(
        &self,
        tenant: TenantId,
        id: EncounterId,
    ) -> impl Future<Output = Result<Option<Encounter>>> + Send {
        (**self).get(tenant, id)
    }
    fn set_ended(
        &self,
        tenant: TenantId,
        id: EncounterId,
        ended_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Encounter>> + Send {
        (**self).set_ended(tenant, id, ended_at, now)
    }
    fn by_person(
        &self,
        tenant: TenantId,
        person: PersonId,
        window: Window,
    ) -> impl Future<Output = Result<Vec<Encounter>>> + Send {
        (**self).by_person(tenant, person, window)
    }
    fn by_member(
        &self,
        tenant: TenantId,
        member: MemberId,
        window: Window,
    ) -> impl Future<Output = Result<Vec<Encounter>>> + Send {
        (**self).by_member(tenant, member, window)
    }
    fn by_context(
        &self,
        tenant: TenantId,
        context: &ContextRef,
        window: Window,
    ) -> impl Future<Output = Result<Vec<Encounter>>> + Send {
        (**self).by_context(tenant, context, window)
    }
    fn relink(
        &self,
        tenant: TenantId,
        id: EncounterId,
        person: Option<PersonId>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Encounter>> + Send {
        (**self).relink(tenant, id, person, now)
    }
}
