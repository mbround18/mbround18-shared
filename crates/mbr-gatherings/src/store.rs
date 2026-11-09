use std::collections::HashMap;
use std::future::{Future, ready};
use std::hash::Hash;
use std::sync::{Mutex, PoisonError};

use mbr_tenancy::{GatheringId, PlaceId, TenantId};

use crate::{Gathering, GatheringsError, Place, Result};

/// Where gatherings and places live. Every read is scoped to one tenant.
pub trait GatheringStore: Send + Sync {
    /// Insert or replace a gathering after [`Gathering::validate`]; an id held by another
    /// tenant is refused.
    fn put_gathering(&self, gathering: Gathering) -> impl Future<Output = Result<()>> + Send;
    /// A tenant's gatherings, by name then id.
    fn gatherings(&self, tenant: TenantId) -> impl Future<Output = Result<Vec<Gathering>>> + Send;
    /// Insert or replace a place after [`Place::validate`]; an id held by another tenant is
    /// refused.
    fn put_place(&self, place: Place) -> impl Future<Output = Result<()>> + Send;
    /// A tenant's places, by name then id.
    fn places(&self, tenant: TenantId) -> impl Future<Output = Result<Vec<Place>>> + Send;
}

pub(crate) fn other_tenant() -> GatheringsError {
    GatheringsError::invalid("id", "belongs to another tenant")
}

/// In-memory [`GatheringStore`].
#[derive(Debug, Default)]
pub struct MemGatheringStore {
    gatherings: Mutex<HashMap<GatheringId, Gathering>>,
    places: Mutex<HashMap<PlaceId, Place>>,
}

fn put<K: Eq + Hash, V>(
    map: &Mutex<HashMap<K, V>>,
    key: K,
    tenant: TenantId,
    value: V,
    tenant_of: fn(&V) -> TenantId,
) -> Result<()> {
    let mut m = map.lock().unwrap_or_else(PoisonError::into_inner);
    if m.get(&key).is_some_and(|old| tenant_of(old) != tenant) {
        return Err(other_tenant());
    }
    m.insert(key, value);
    drop(m);
    Ok(())
}

fn list<K, V: Clone>(
    map: &Mutex<HashMap<K, V>>,
    keep: impl Fn(&V) -> bool,
    order: impl Fn(&V, &V) -> std::cmp::Ordering,
) -> Vec<V> {
    let mut out: Vec<V> = {
        let m = map.lock().unwrap_or_else(PoisonError::into_inner);
        m.values().filter(|v| keep(v)).cloned().collect()
    };
    out.sort_by(order);
    out
}

impl GatheringStore for MemGatheringStore {
    fn put_gathering(&self, g: Gathering) -> impl Future<Output = Result<()>> + Send {
        ready(
            g.validate()
                .and_then(|()| put(&self.gatherings, g.id, g.tenant, g, |o| o.tenant)),
        )
    }

    fn gatherings(&self, tenant: TenantId) -> impl Future<Output = Result<Vec<Gathering>>> + Send {
        ready(Ok(list(
            &self.gatherings,
            |g| g.tenant == tenant,
            |a, b| (&a.name, a.id).cmp(&(&b.name, b.id)),
        )))
    }

    fn put_place(&self, p: Place) -> impl Future<Output = Result<()>> + Send {
        ready(
            p.validate()
                .and_then(|()| put(&self.places, p.id, p.tenant, p, |o| o.tenant)),
        )
    }

    fn places(&self, tenant: TenantId) -> impl Future<Output = Result<Vec<Place>>> + Send {
        ready(Ok(list(
            &self.places,
            |p| p.tenant == tenant,
            |a, b| (&a.name, a.id).cmp(&(&b.name, b.id)),
        )))
    }
}
