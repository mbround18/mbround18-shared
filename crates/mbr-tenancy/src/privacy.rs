//! Per-person export and delete, and retention purge, across every store (FR-702).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, Months, Utc};
use serde::{Deserialize, Serialize};

use crate::{Action, PersonId, Result, Role, TenantId, authorize};

/// A boxed, `Send` future, so [`PersonalData`] is object-safe.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How long a tenant keeps personal data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RetentionPolicy {
    /// Calendar months to keep records; `None` keeps them until deleted.
    pub months: Option<u16>,
}

impl RetentionPolicy {
    /// Keep records for `months` calendar months.
    #[must_use]
    pub const fn months(months: u16) -> Self {
        Self {
            months: Some(months),
        }
    }

    /// Records older than this are purged; `None` when nothing expires.
    #[must_use]
    pub fn cutoff(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        now.checked_sub_months(Months::new(u32::from(self.months?)))
    }
}

/// One store's part of a person's data: implemented by every capability's store, so this
/// crate never depends on them.
pub trait PersonalData: Send + Sync {
    /// The record kind, e.g. `encounter`.
    fn kind(&self) -> &'static str;
    /// Every record about the person in the tenant, as JSON.
    fn export_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, Result<Vec<serde_json::Value>>>;
    /// Remove every record about the person; returns how many went.
    fn delete_person(&self, tenant: TenantId, person: PersonId) -> BoxFuture<'_, Result<u64>>;
    /// Remove every record created before `cutoff`, raw values included.
    fn purge_before(&self, tenant: TenantId, cutoff: DateTime<Utc>) -> BoxFuture<'_, Result<u64>>;
}

/// One store's export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonExport {
    /// [`PersonalData::kind`].
    pub kind: String,
    /// The records.
    pub records: Vec<serde_json::Value>,
}

/// Counts per record kind.
pub type Counts = Vec<(&'static str, u64)>;

/// Runs export, delete and purge over every registered store, after a role check.
#[derive(Clone, Default)]
pub struct Privacy {
    sources: Vec<Arc<dyn PersonalData>>,
}

impl std::fmt::Debug for Privacy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kinds: Vec<_> = self.sources.iter().map(|s| s.kind()).collect();
        f.debug_struct("Privacy").field("sources", &kinds).finish()
    }
}

impl Privacy {
    /// No sources yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a store.
    #[must_use]
    pub fn source(mut self, source: Arc<dyn PersonalData>) -> Self {
        self.sources.push(source);
        self
    }

    /// Everything about `person`, one entry per store. Owners only.
    ///
    /// # Errors
    /// `Forbidden` for other roles; the first store error.
    pub async fn export(
        &self,
        role: Role,
        tenant: TenantId,
        person: PersonId,
    ) -> Result<Vec<PersonExport>> {
        authorize(role, Action::BulkExport)?;
        let mut out = Vec::with_capacity(self.sources.len());
        for s in &self.sources {
            let records = s.export_person(tenant, person).await?;
            out.push(PersonExport {
                kind: s.kind().to_owned(),
                records,
            });
        }
        Ok(out)
    }

    /// Delete everything about `person`. Owners only.
    ///
    /// # Errors
    /// `Forbidden` for other roles; the first store error.
    pub async fn delete(&self, role: Role, tenant: TenantId, person: PersonId) -> Result<Counts> {
        authorize(role, Action::BulkDelete)?;
        let mut out = Vec::with_capacity(self.sources.len());
        for s in &self.sources {
            out.push((s.kind(), s.delete_person(tenant, person).await?));
        }
        Ok(out)
    }

    /// Purge records older than the policy allows. Owners only; nothing when the policy keeps
    /// records forever.
    ///
    /// # Errors
    /// `Forbidden` for other roles; the first store error.
    pub async fn purge(
        &self,
        role: Role,
        tenant: TenantId,
        policy: &RetentionPolicy,
        now: DateTime<Utc>,
    ) -> Result<Counts> {
        authorize(role, Action::BulkDelete)?;
        let Some(cutoff) = policy.cutoff(now) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::with_capacity(self.sources.len());
        for s in &self.sources {
            out.push((s.kind(), s.purge_before(tenant, cutoff).await?));
        }
        Ok(out)
    }
}
