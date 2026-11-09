use std::collections::HashMap;
use std::future::{Future, ready};
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Utc};
use mbr_codes::CodeId;
use mbr_tenancy::{BoxFuture, PersonId, PersonalData, TenantId};

use crate::{PeopleError, Person, PersonStore, Result};

#[derive(Debug, Default)]
struct Inner {
    people: HashMap<PersonId, Person>,
    dismissed: Vec<(TenantId, PersonId, PersonId)>,
}

impl Inner {
    fn resolve(&self, tenant: TenantId, id: PersonId) -> Option<&Person> {
        self.people
            .values()
            .find(|p| p.tenant == tenant && p.answers_to(id))
    }

    fn check_codes(&self, p: &Person) -> Result<()> {
        for c in &p.code_ids {
            if self
                .people
                .values()
                .any(|o| o.tenant == p.tenant && o.id != p.id && o.code_ids.contains(c))
            {
                return Err(PeopleError::CodeTaken {
                    issuer: c.issuer.clone(),
                    id: c.id.clone(),
                });
            }
        }
        Ok(())
    }

    fn insert(&mut self, p: Person) -> Result<()> {
        if self.people.contains_key(&p.id) {
            return Err(PeopleError::Invalid {
                field: "id",
                reason: "already exists".into(),
            });
        }
        self.check_codes(&p)?;
        self.people.insert(p.id, p);
        Ok(())
    }

    fn update(&mut self, p: Person) -> Result<()> {
        if self.people.get(&p.id).is_none_or(|o| o.tenant != p.tenant) {
            return Err(PeopleError::NotFound(p.id.0.to_string()));
        }
        self.check_codes(&p)?;
        self.people.insert(p.id, p);
        Ok(())
    }

    fn merge(
        &mut self,
        tenant: TenantId,
        keep: PersonId,
        other: PersonId,
        now: DateTime<Utc>,
    ) -> Result<Person> {
        let found = |id: PersonId| {
            self.resolve(tenant, id)
                .cloned()
                .ok_or_else(|| PeopleError::NotFound(id.0.to_string()))
        };
        let (k, o) = (found(keep)?, found(other)?);
        let merged = crate::merge(k, o, now)?;
        self.people.remove(&other);
        self.people.retain(|_, p| {
            !(p.tenant == tenant && p.id != merged.id && merged.aliases.contains(&p.id))
        });
        self.people.insert(merged.id, merged.clone());
        Ok(merged)
    }
}

/// In-memory [`PersonStore`] and [`PersonalData`] (kind `person`).
#[derive(Debug, Default)]
pub struct MemPersonStore {
    inner: Mutex<Inner>,
}

impl MemPersonStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        f(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl PersonStore for MemPersonStore {
    fn get(
        &self,
        tenant: TenantId,
        id: PersonId,
    ) -> impl Future<Output = Result<Option<Person>>> + Send {
        ready(Ok(self.with(|i| i.resolve(tenant, id).cloned())))
    }

    fn find_by_code(
        &self,
        tenant: TenantId,
        code: &CodeId,
    ) -> impl Future<Output = Result<Option<Person>>> + Send {
        ready(Ok(self.with(|i| {
            i.people
                .values()
                .find(|p| p.tenant == tenant && p.code_ids.contains(code))
                .cloned()
        })))
    }

    fn insert(&self, person: Person) -> impl Future<Output = Result<()>> + Send {
        ready(self.with(|i| i.insert(person)))
    }

    fn update(&self, person: Person) -> impl Future<Output = Result<()>> + Send {
        ready(self.with(|i| i.update(person)))
    }

    fn list(&self, tenant: TenantId) -> impl Future<Output = Result<Vec<Person>>> + Send {
        let mut out: Vec<Person> = self.with(|i| {
            i.people
                .values()
                .filter(|p| p.tenant == tenant)
                .cloned()
                .collect()
        });
        out.sort_by_key(|p| (p.created_at, p.id));
        ready(Ok(out))
    }

    fn merge(
        &self,
        tenant: TenantId,
        keep: PersonId,
        other: PersonId,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Person>> + Send {
        ready(self.with(|i| i.merge(tenant, keep, other, now)))
    }

    fn dismiss(
        &self,
        tenant: TenantId,
        a: PersonId,
        b: PersonId,
    ) -> impl Future<Output = Result<()>> + Send {
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        self.with(|i| {
            if !i.dismissed.contains(&(tenant, a, b)) {
                i.dismissed.push((tenant, a, b));
            }
        });
        ready(Ok(()))
    }

    fn dismissed(
        &self,
        tenant: TenantId,
    ) -> impl Future<Output = Result<Vec<(PersonId, PersonId)>>> + Send {
        ready(Ok(self.with(|i| {
            i.dismissed
                .iter()
                .filter(|d| d.0 == tenant)
                .map(|&(_, a, b)| (a, b))
                .collect()
        })))
    }
}

impl PersonalData for MemPersonStore {
    fn kind(&self) -> &'static str {
        "person"
    }

    fn export_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<Vec<serde_json::Value>>> {
        let found = self.with(|i| i.resolve(tenant, person).cloned());
        Box::pin(ready(
            found
                .map(|p| {
                    serde_json::to_value(p)
                        .map_err(|e| mbr_tenancy::TenancyError::Store(e.to_string()))
                })
                .into_iter()
                .collect(),
        ))
    }

    fn delete_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        let n = self.with(|i| {
            let before = i.people.len();
            i.people
                .retain(|_, p| !(p.tenant == tenant && p.answers_to(person)));
            i.dismissed
                .retain(|d| !(d.0 == tenant && (d.1 == person || d.2 == person)));
            before - i.people.len()
        });
        Box::pin(ready(Ok(n as u64)))
    }

    fn purge_before(
        &self,
        tenant: TenantId,
        cutoff: DateTime<Utc>,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        let n = self.with(|i| {
            let before = i.people.len();
            i.people
                .retain(|_, p| !(p.tenant == tenant && p.created_at < cutoff));
            before - i.people.len()
        });
        Box::pin(ready(Ok(n as u64)))
    }
}
