use std::collections::HashMap;
use std::future::{Future, ready};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::text::clean_capped;
use crate::{Result, RetentionPolicy, Role, TenancyError, TenantId};

/// A paying customer or owning organisation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Tenant {
    /// Its id.
    pub id: TenantId,
    /// 1 to 200 characters.
    pub name: String,
    /// How long personal data is kept.
    pub retention: RetentionPolicy,
}

impl Tenant {
    /// A checked tenant.
    ///
    /// # Errors
    /// `Invalid` when the name is empty or over 200 characters.
    pub fn new(id: TenantId, name: &str, retention: RetentionPolicy) -> Result<Self> {
        let name = clean_capped("name", Some(name), 200)?.ok_or_else(|| TenancyError::Invalid {
            field: "name",
            reason: "required".into(),
        })?;
        Ok(Self {
            id,
            name,
            retention,
        })
    }
}

/// A 006 identity's role in a tenant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Member {
    /// The tenant.
    pub tenant: TenantId,
    /// The 006 `UserId` text (`issuer#subject`), 1 to 400 characters.
    pub user: String,
    /// The role.
    pub role: Role,
}

/// Where tenants and members live.
pub trait TenantStore: Send + Sync {
    /// Insert or replace a tenant.
    fn put_tenant(&self, tenant: Tenant) -> impl Future<Output = Result<()>> + Send;
    /// A tenant by id.
    fn tenant(&self, id: TenantId) -> impl Future<Output = Result<Option<Tenant>>> + Send;
    /// Insert or replace a member.
    fn put_member(&self, member: Member) -> impl Future<Output = Result<()>> + Send;
    /// A member of a tenant by user id.
    fn member(
        &self,
        tenant: TenantId,
        user: &str,
    ) -> impl Future<Output = Result<Option<Member>>> + Send;
    /// Every member of a tenant.
    fn members(&self, tenant: TenantId) -> impl Future<Output = Result<Vec<Member>>> + Send;
}

/// In-memory [`TenantStore`].
#[derive(Debug, Default)]
pub struct MemTenantStore {
    tenants: Mutex<HashMap<TenantId, Tenant>>,
    members: Mutex<HashMap<(TenantId, String), Member>>,
}

impl MemTenantStore {
    fn put_member_now(&self, member: Member) -> Result<()> {
        let n = member.user.chars().count();
        if n == 0 || n > 400 {
            return Err(TenancyError::Invalid {
                field: "user",
                reason: "1 to 400 characters".into(),
            });
        }
        self.members
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((member.tenant, member.user.clone()), member);
        Ok(())
    }

    fn members_now(&self, tenant: TenantId) -> Vec<Member> {
        let mut out: Vec<_> = {
            let m = self.members.lock().unwrap_or_else(PoisonError::into_inner);
            m.values().filter(|x| x.tenant == tenant).cloned().collect()
        };
        out.sort_by(|a, b| a.user.cmp(&b.user));
        out
    }
}

impl TenantStore for MemTenantStore {
    fn put_tenant(&self, tenant: Tenant) -> impl Future<Output = Result<()>> + Send {
        self.tenants
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(tenant.id, tenant);
        ready(Ok(()))
    }

    fn tenant(&self, id: TenantId) -> impl Future<Output = Result<Option<Tenant>>> + Send {
        ready(Ok(self
            .tenants
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .cloned()))
    }

    fn put_member(&self, member: Member) -> impl Future<Output = Result<()>> + Send {
        ready(self.put_member_now(member))
    }

    fn member(
        &self,
        tenant: TenantId,
        user: &str,
    ) -> impl Future<Output = Result<Option<Member>>> + Send {
        let m = self.members.lock().unwrap_or_else(PoisonError::into_inner);
        ready(Ok(m.get(&(tenant, user.to_owned())).cloned()))
    }

    fn members(&self, tenant: TenantId) -> impl Future<Output = Result<Vec<Member>>> + Send {
        ready(Ok(self.members_now(tenant)))
    }
}
