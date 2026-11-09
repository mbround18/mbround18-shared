use std::collections::HashMap;
use std::future::{Future, ready};
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Utc};
use mbr_tenancy::{
    BoxFuture, ContextRef, EncounterId, MemberId, PersonId, PersonalData, TenancyError, TenantId,
};

use crate::{Encounter, EncounterStore, EncountersError, Recorded, Result, Window};

/// In-memory [`EncounterStore`] and [`PersonalData`] (kind `encounter`).
#[derive(Debug, Default)]
pub struct MemEncounterStore {
    inner: Mutex<HashMap<EncounterId, Encounter>>,
}

impl MemEncounterStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut HashMap<EncounterId, Encounter>) -> T) -> T {
        f(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn list(
        &self,
        tenant: TenantId,
        window: Window,
        keep: impl Fn(&Encounter) -> bool,
    ) -> Vec<Encounter> {
        let mut out: Vec<Encounter> = self.with(|m| {
            m.values()
                .filter(|e| e.tenant == tenant && window.contains(e.occurred_at) && keep(e))
                .cloned()
                .collect()
        });
        out.sort_by_key(|e| (e.occurred_at, e.id));
        out
    }

    fn edit(
        &self,
        tenant: TenantId,
        id: EncounterId,
        f: impl FnOnce(&mut Encounter) -> Result<()>,
    ) -> Result<Encounter> {
        self.with(|m| {
            let e = m
                .get_mut(&id)
                .filter(|e| e.tenant == tenant)
                .ok_or_else(|| EncountersError::NotFound(id.to_string()))?;
            let mut next = e.clone();
            f(&mut next)?;
            *e = next.clone();
            Ok(next)
        })
    }
}

fn record(m: &mut HashMap<EncounterId, Encounter>, e: Encounter) -> Result<Recorded> {
    let same_raw = e.raw.as_ref().and_then(|raw| {
        m.values()
            .find(|o| o.tenant == e.tenant && o.context == e.context && o.raw.as_ref() == Some(raw))
    });
    if let Some(existing) = same_raw {
        return Ok(Recorded {
            encounter: existing.clone(),
            again: true,
        });
    }
    if let Some(existing) = m.get(&e.id) {
        if existing.tenant != e.tenant {
            return Err(EncountersError::Invalid {
                field: "id",
                reason: "already exists".into(),
            });
        }
        return Ok(Recorded {
            encounter: existing.clone(),
            again: true,
        });
    }
    m.insert(e.id, e.clone());
    Ok(Recorded {
        encounter: e,
        again: false,
    })
}

impl EncounterStore for MemEncounterStore {
    fn record(&self, e: Encounter) -> impl Future<Output = Result<Recorded>> + Send {
        ready(self.with(|m| record(m, e)))
    }

    fn get(
        &self,
        tenant: TenantId,
        id: EncounterId,
    ) -> impl Future<Output = Result<Option<Encounter>>> + Send {
        ready(Ok(
            self.with(|m| m.get(&id).filter(|e| e.tenant == tenant).cloned())
        ))
    }

    fn set_ended(
        &self,
        tenant: TenantId,
        id: EncounterId,
        ended_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Encounter>> + Send {
        ready(self.edit(tenant, id, |e| crate::set_ended(e, ended_at, now)))
    }

    fn by_person(
        &self,
        tenant: TenantId,
        person: PersonId,
        window: Window,
    ) -> impl Future<Output = Result<Vec<Encounter>>> + Send {
        ready(Ok(self.list(tenant, window, |e| e.person == Some(person))))
    }

    fn by_member(
        &self,
        tenant: TenantId,
        member: MemberId,
        window: Window,
    ) -> impl Future<Output = Result<Vec<Encounter>>> + Send {
        ready(Ok(
            self.list(tenant, window, |e| e.recorded_by == Some(member))
        ))
    }

    fn by_context(
        &self,
        tenant: TenantId,
        context: &ContextRef,
        window: Window,
    ) -> impl Future<Output = Result<Vec<Encounter>>> + Send {
        ready(Ok(self.list(tenant, window, |e| &e.context == context)))
    }

    fn relink(
        &self,
        tenant: TenantId,
        id: EncounterId,
        person: Option<PersonId>,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Encounter>> + Send {
        ready(self.edit(tenant, id, |e| {
            e.person = person;
            e.updated_at = now;
            Ok(())
        }))
    }
}

impl PersonalData for MemEncounterStore {
    fn kind(&self) -> &'static str {
        crate::KIND
    }

    fn export_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<Vec<serde_json::Value>>> {
        let found = self.list(tenant, Window::ALL, |e| e.person == Some(person));
        Box::pin(ready(
            found
                .iter()
                .map(|e| serde_json::to_value(e).map_err(|e| TenancyError::Store(e.to_string())))
                .collect(),
        ))
    }

    fn delete_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        Box::pin(ready(Ok(
            self.remove(|e| e.tenant == tenant && e.person == Some(person))
        )))
    }

    fn purge_before(
        &self,
        tenant: TenantId,
        cutoff: DateTime<Utc>,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        Box::pin(ready(Ok(
            self.remove(|e| e.tenant == tenant && e.created_at < cutoff)
        )))
    }
}

impl MemEncounterStore {
    fn remove(&self, gone: impl Fn(&Encounter) -> bool) -> u64 {
        self.with(|m| {
            let before = m.len();
            m.retain(|_, e| !gone(e));
            (before - m.len()) as u64
        })
    }
}
