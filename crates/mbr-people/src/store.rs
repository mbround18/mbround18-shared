use std::future::Future;

use chrono::{DateTime, Utc};
use mbr_codes::CodeId;
use mbr_tenancy::{PersonId, TenantId};

use crate::{MergeSuggestion, Person, Result, suggest_merges};

/// Where people live. Every call is tenant-scoped (FR-701); ids from another tenant are
/// `NotFound`. A code id belongs to at most one person per tenant (`CodeTaken`).
pub trait PersonStore: Send + Sync {
    /// The person with this id, or the one it was merged into.
    fn get(
        &self,
        tenant: TenantId,
        id: PersonId,
    ) -> impl Future<Output = Result<Option<Person>>> + Send;
    /// The person holding this code id.
    fn find_by_code(
        &self,
        tenant: TenantId,
        code: &CodeId,
    ) -> impl Future<Output = Result<Option<Person>>> + Send;
    /// Store a new person.
    fn insert(&self, person: Person) -> impl Future<Output = Result<()>> + Send;
    /// Replace an existing person (`NotFound` otherwise).
    fn update(&self, person: Person) -> impl Future<Output = Result<()>> + Send;
    /// Everyone in the tenant, oldest first.
    fn list(&self, tenant: TenantId) -> impl Future<Output = Result<Vec<Person>>> + Send;
    /// Confirm a suggestion: [`crate::merge`] `other` into `keep` and drop `other`'s row; its
    /// id keeps resolving to `keep`.
    fn merge(
        &self,
        tenant: TenantId,
        keep: PersonId,
        other: PersonId,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Person>> + Send;
    /// Never suggest this pair again (either order).
    fn dismiss(
        &self,
        tenant: TenantId,
        a: PersonId,
        b: PersonId,
    ) -> impl Future<Output = Result<()>> + Send;
    /// The dismissed pairs.
    fn dismissed(
        &self,
        tenant: TenantId,
    ) -> impl Future<Output = Result<Vec<(PersonId, PersonId)>>> + Send;
}

/// A shared store is a store, so one adapter can back `Capture` and `Privacy` at once.
impl<T: PersonStore + ?Sized> PersonStore for std::sync::Arc<T> {
    fn get(
        &self,
        tenant: TenantId,
        id: PersonId,
    ) -> impl Future<Output = Result<Option<Person>>> + Send {
        (**self).get(tenant, id)
    }
    fn find_by_code(
        &self,
        tenant: TenantId,
        code: &CodeId,
    ) -> impl Future<Output = Result<Option<Person>>> + Send {
        (**self).find_by_code(tenant, code)
    }
    fn insert(&self, person: Person) -> impl Future<Output = Result<()>> + Send {
        (**self).insert(person)
    }
    fn update(&self, person: Person) -> impl Future<Output = Result<()>> + Send {
        (**self).update(person)
    }
    fn list(&self, tenant: TenantId) -> impl Future<Output = Result<Vec<Person>>> + Send {
        (**self).list(tenant)
    }
    fn merge(
        &self,
        tenant: TenantId,
        keep: PersonId,
        other: PersonId,
        now: DateTime<Utc>,
    ) -> impl Future<Output = Result<Person>> + Send {
        (**self).merge(tenant, keep, other, now)
    }
    fn dismiss(
        &self,
        tenant: TenantId,
        a: PersonId,
        b: PersonId,
    ) -> impl Future<Output = Result<()>> + Send {
        (**self).dismiss(tenant, a, b)
    }
    fn dismissed(
        &self,
        tenant: TenantId,
    ) -> impl Future<Output = Result<Vec<(PersonId, PersonId)>>> + Send {
        (**self).dismissed(tenant)
    }
}

/// [`suggest_merges`] over a store's people and dismissals.
///
/// # Errors
/// The store's.
pub async fn suggestions<S: PersonStore>(
    store: &S,
    tenant: TenantId,
) -> Result<Vec<MergeSuggestion>> {
    let people = store.list(tenant).await?;
    let dismissed = store.dismissed(tenant).await?;
    Ok(suggest_merges(&people, &dismissed))
}
