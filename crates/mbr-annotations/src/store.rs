use std::collections::HashMap;
use std::future::{Future, ready};
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Utc};
use mbr_tenancy::{BoxFuture, PersonId, PersonalData, SubjectRef, TenancyError, TenantId};

use crate::{Annotations, KIND, Result, TagSet};

/// Where tag sets and annotations live. Every call is tenant-scoped.
pub trait AnnotationStore: Send + Sync {
    /// The tenant's tag set for a subject kind.
    fn tag_set(
        &self,
        tenant: TenantId,
        subject_kind: &str,
    ) -> impl Future<Output = Result<Option<TagSet>>> + Send;
    /// Insert or replace a tag set. Subjects keep tags the new set drops.
    fn put_tag_set(&self, set: TagSet) -> impl Future<Output = Result<()>> + Send;
    /// The annotations on a subject.
    fn get(
        &self,
        tenant: TenantId,
        subject: &SubjectRef,
    ) -> impl Future<Output = Result<Option<Annotations>>> + Send;
    /// Insert or replace a subject's annotations, stamped `updated_at = now` (retention purge
    /// uses it).
    fn put(
        &self,
        tenant: TenantId,
        annotations: Annotations,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<()>> + Send;
}

type Key = (TenantId, SubjectRef);

/// In-memory [`AnnotationStore`], also a `PersonalData` source for subjects of kind `person`.
#[derive(Debug, Default)]
pub struct MemAnnotationStore {
    sets: Mutex<HashMap<(TenantId, String), TagSet>>,
    notes: Mutex<HashMap<Key, (Annotations, DateTime<Utc>)>>,
}

impl MemAnnotationStore {
    fn remove_where(&self, keep: impl Fn(&Key, &DateTime<Utc>) -> bool) -> u64 {
        let mut notes = self.notes.lock().unwrap_or_else(PoisonError::into_inner);
        let before = notes.len();
        notes.retain(|k, (_, at)| keep(k, at));
        (before - notes.len()) as u64
    }

    fn about(&self, tenant: TenantId, person: PersonId) -> Vec<serde_json::Value> {
        let subject = SubjectRef::person(person);
        let notes = self.notes.lock().unwrap_or_else(PoisonError::into_inner);
        notes
            .get(&(tenant, subject))
            .and_then(|(a, _)| serde_json::to_value(a).ok())
            .into_iter()
            .collect()
    }
}

impl AnnotationStore for MemAnnotationStore {
    fn tag_set(
        &self,
        tenant: TenantId,
        subject_kind: &str,
    ) -> impl Future<Output = Result<Option<TagSet>>> + Send {
        let sets = self.sets.lock().unwrap_or_else(PoisonError::into_inner);
        ready(Ok(sets.get(&(tenant, subject_kind.to_owned())).cloned()))
    }

    fn put_tag_set(&self, set: TagSet) -> impl Future<Output = Result<()>> + Send {
        ready(set.validate().map(|()| {
            self.sets
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert((set.tenant, set.subject_kind.clone()), set);
        }))
    }

    fn get(
        &self,
        tenant: TenantId,
        subject: &SubjectRef,
    ) -> impl Future<Output = Result<Option<Annotations>>> + Send {
        let notes = self.notes.lock().unwrap_or_else(PoisonError::into_inner);
        ready(Ok(notes
            .get(&(tenant, subject.clone()))
            .map(|(a, _)| a.clone())))
    }

    fn put(
        &self,
        tenant: TenantId,
        annotations: Annotations,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<()>> + Send {
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((tenant, annotations.subject.clone()), (annotations, now));
        ready(Ok(()))
    }
}

impl PersonalData for MemAnnotationStore {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn export_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<Vec<serde_json::Value>>> {
        Box::pin(ready(Ok(self.about(tenant, person))))
    }

    fn delete_person(
        &self,
        tenant: TenantId,
        person: PersonId,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        let subject = SubjectRef::person(person);
        let n = self.remove_where(|(t, s), _| !(*t == tenant && *s == subject));
        Box::pin(ready(Ok(n)))
    }

    fn purge_before(
        &self,
        tenant: TenantId,
        cutoff: DateTime<Utc>,
    ) -> BoxFuture<'_, mbr_tenancy::Result<u64>> {
        let n = self.remove_where(|(t, _), at| !(*t == tenant && *at < cutoff));
        Box::pin(ready(Ok::<_, TenancyError>(n)))
    }
}
