//! [`MemGrantStore`]: every store operation in one in-process map, for tests and single-process
//! services. State is lost on restart.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::SystemTime;

use mbr_auth_core::{StoreError, TokenHash};
use url::Url;

use crate::model::{
    AuthorizationRequest, Client, ClientKind, Code, EndReason, Grant, GrantSummary, TokenKind,
    TokenRecord,
};
use crate::scopes::ScopeSet;
use crate::store::{CodeTake, GrantStore, Rotation, SweepPolicy, SweepReport};

#[derive(Default)]
struct State {
    clients: HashMap<String, Client>,
    requests: HashMap<String, AuthorizationRequest>,
    grants: HashMap<String, Grant>,
    codes: HashMap<String, Code>,
    tokens: HashMap<String, TokenRecord>,
}

/// An in-memory [`GrantStore`].
#[derive(Default)]
pub struct MemGrantStore {
    state: Mutex<State>,
}

impl std::fmt::Debug for MemGrantStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemGrantStore").finish_non_exhaustive()
    }
}

impl MemGrantStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> Result<T, StoreError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| StoreError::unavailable(std::io::Error::other("store lock poisoned")))?;
        Ok(f(&mut guard))
    }

    /// Everything stored, as text: lets a test check no plain token was kept.
    #[doc(hidden)]
    #[must_use]
    pub fn debug_dump(&self) -> String {
        self.with(|s| {
            format!(
                "{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
                s.clients.values().collect::<Vec<_>>(),
                s.requests.values().collect::<Vec<_>>(),
                s.grants.values().collect::<Vec<_>>(),
                s.codes.values().collect::<Vec<_>>(),
                s.tokens.values().collect::<Vec<_>>(),
            )
        })
        .unwrap_or_default()
    }
}

const fn end(grant: &mut Grant, reason: EndReason, at: SystemTime) {
    if grant.ended_at.is_none() {
        grant.ended_at = Some(at);
        grant.end_reason = Some(reason);
    }
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "the memory store answers synchronously"
)]
impl GrantStore for MemGrantStore {
    async fn put_client(&self, client: &Client) -> Result<(), StoreError> {
        self.with(|s| {
            s.clients.insert(client.id.clone(), client.clone());
        })
    }

    async fn client(&self, id: &str) -> Result<Option<Client>, StoreError> {
        self.with(|s| s.clients.get(id).cloned())
    }

    async fn put_request(&self, request: &AuthorizationRequest) -> Result<(), StoreError> {
        self.with(|s| {
            if s.requests.contains_key(&request.id) {
                return Err(StoreError::Conflict);
            }
            s.requests.insert(request.id.clone(), request.clone());
            Ok(())
        })?
    }

    async fn peek_request(&self, id: &str) -> Result<Option<AuthorizationRequest>, StoreError> {
        self.with(|s| s.requests.get(id).cloned())
    }

    async fn take_request(&self, id: &str) -> Result<Option<AuthorizationRequest>, StoreError> {
        self.with(|s| s.requests.remove(id))
    }

    async fn create_grant(&self, grant: &Grant, code: &Code) -> Result<(), StoreError> {
        self.with(|s| {
            if s.grants.contains_key(&grant.id) || s.codes.contains_key(code.hash.as_str()) {
                return Err(StoreError::Conflict);
            }
            s.grants.insert(grant.id.clone(), grant.clone());
            s.codes.insert(code.hash.as_str().to_owned(), code.clone());
            Ok(())
        })?
    }

    async fn take_code(&self, hash: &TokenHash, now: SystemTime) -> Result<CodeTake, StoreError> {
        self.with(|s| match s.codes.get_mut(hash.as_str()) {
            None => CodeTake::Unknown,
            Some(code) if code.consumed_at.is_some() => CodeTake::Consumed {
                grant_id: code.grant_id.clone(),
            },
            Some(code) => {
                code.consumed_at = Some(now);
                CodeTake::Fresh(Box::new(code.clone()))
            }
        })
    }

    async fn issue(&self, access: &TokenRecord, refresh: &TokenRecord) -> Result<(), StoreError> {
        self.with(|s| {
            if s.tokens.contains_key(access.hash.as_str())
                || s.tokens.contains_key(refresh.hash.as_str())
            {
                return Err(StoreError::Conflict);
            }
            s.tokens
                .insert(access.hash.as_str().to_owned(), access.clone());
            s.tokens
                .insert(refresh.hash.as_str().to_owned(), refresh.clone());
            Ok(())
        })?
    }

    async fn rotate_refresh(
        &self,
        old: &TokenHash,
        access: &TokenRecord,
        refresh: &TokenRecord,
        narrow: Option<&ScopeSet>,
        now: SystemTime,
    ) -> Result<Rotation, StoreError> {
        self.with(|s| {
            let Some(record) = s.tokens.get(old.as_str()) else {
                return Rotation::Unknown;
            };
            if record.kind != TokenKind::Refresh {
                return Rotation::Unknown;
            }
            let grant_id = record.grant_id.clone();
            if record.rotated_at.is_some() {
                return Rotation::Reused { grant_id };
            }
            let Some(grant) = s.grants.get_mut(&grant_id) else {
                return Rotation::Unknown;
            };
            if !grant.is_active() {
                return Rotation::Unknown;
            }
            if let Some(scopes) = narrow {
                grant.scopes = scopes.clone();
            }
            let grant = grant.clone();
            if let Some(record) = s.tokens.get_mut(old.as_str()) {
                record.rotated_at = Some(now);
            }
            s.tokens
                .insert(access.hash.as_str().to_owned(), access.clone());
            s.tokens
                .insert(refresh.hash.as_str().to_owned(), refresh.clone());
            Rotation::Rotated(Box::new(grant))
        })
    }

    async fn access(&self, hash: &TokenHash) -> Result<Option<(TokenRecord, Grant)>, StoreError> {
        self.with(|s| {
            let record = s.tokens.get(hash.as_str())?;
            if record.kind != TokenKind::Access {
                return None;
            }
            let grant = s.grants.get(&record.grant_id)?;
            Some((record.clone(), grant.clone()))
        })
    }

    async fn token_grant(&self, hash: &TokenHash) -> Result<Option<String>, StoreError> {
        self.with(|s| s.tokens.get(hash.as_str()).map(|t| t.grant_id.clone()))
    }

    async fn grant(&self, id: &str) -> Result<Option<Grant>, StoreError> {
        self.with(|s| s.grants.get(id).cloned())
    }

    async fn active_grant_for(
        &self,
        subject: &str,
        client_id: &str,
        resource: &Url,
    ) -> Result<Option<Grant>, StoreError> {
        self.with(|s| {
            s.grants
                .values()
                .filter(|g| {
                    g.is_active()
                        && g.subject == subject
                        && g.client_id == client_id
                        && g.resource == *resource
                })
                .max_by_key(|g| g.created_at)
                .cloned()
        })
    }

    async fn end_grant(
        &self,
        id: &str,
        reason: EndReason,
        at: SystemTime,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(grant) = s.grants.get_mut(id) {
                end(grant, reason, at);
            }
        })
    }

    async fn touch_grant(&self, id: &str, at: SystemTime) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(grant) = s.grants.get_mut(id)
                && at > grant.last_used_at
            {
                grant.last_used_at = at;
            }
        })
    }

    async fn grants_for(&self, subject: &str) -> Result<Vec<GrantSummary>, StoreError> {
        self.with(|s| {
            let mut out: Vec<_> = s
                .grants
                .values()
                .filter(|g| g.is_active() && g.subject == subject)
                .map(|g| GrantSummary {
                    grant_id: g.id.clone(),
                    client_id: g.client_id.clone(),
                    client_name: s
                        .clients
                        .get(&g.client_id)
                        .map_or_else(|| g.client_id.clone(), |c| c.name.clone()),
                    scopes: g.scopes.clone(),
                    resource: g.resource.clone(),
                    created_at: g.created_at,
                    last_used_at: g.last_used_at,
                })
                .collect();
            out.sort_by(|a, b| {
                b.created_at
                    .cmp(&a.created_at)
                    .then(a.grant_id.cmp(&b.grant_id))
            });
            out
        })
    }

    async fn sweep(
        &self,
        now: SystemTime,
        policy: &SweepPolicy,
    ) -> Result<SweepReport, StoreError> {
        self.with(|s| {
            let mut report = SweepReport::default();
            let before = s.requests.len();
            s.requests.retain(|_, r| r.expires_at > now);
            report.requests = (before - s.requests.len()) as u64;

            let before = s.codes.len();
            s.codes.retain(|_, c| c.expires_at > now);
            report.codes = (before - s.codes.len()) as u64;

            let before = s.tokens.len();
            s.tokens.retain(|_, t| {
                !(t.kind == TokenKind::Access && t.expires_at.is_some_and(|e| e <= now))
            });
            report.tokens = (before - s.tokens.len()) as u64;

            for grant in s.grants.values_mut().filter(|g| g.is_active()) {
                let idle = now
                    .duration_since(grant.last_used_at)
                    .is_ok_and(|d| d > policy.idle_limit);
                let old = policy
                    .max_lifetime
                    .is_some_and(|max| now.duration_since(grant.created_at).is_ok_and(|d| d > max));
                if old {
                    end(grant, EndReason::MaxLifetime, now);
                    report.grants_ended += 1;
                } else if idle {
                    end(grant, EndReason::Idle, now);
                    report.grants_ended += 1;
                }
            }

            let gone: Vec<String> = s
                .grants
                .values()
                .filter(|g| {
                    g.ended_at.is_some_and(|at| {
                        now.duration_since(at).is_ok_and(|d| d > policy.keep_ended)
                    })
                })
                .map(|g| g.id.clone())
                .collect();
            for id in &gone {
                s.grants.remove(id);
            }
            s.tokens.retain(|_, t| !gone.contains(&t.grant_id));
            s.codes.retain(|_, c| !gone.contains(&c.grant_id));
            report.grants_deleted = gone.len() as u64;

            let used: std::collections::HashSet<&str> =
                s.grants.values().map(|g| g.client_id.as_str()).collect();
            let unused: Vec<String> = s
                .clients
                .values()
                .filter(|c| {
                    c.kind == ClientKind::Dynamic
                        && !used.contains(c.id.as_str())
                        && !s.requests.values().any(|r| r.client_id == c.id)
                        && now
                            .duration_since(c.created_at)
                            .is_ok_and(|d| d > policy.unused_client_after)
                })
                .map(|c| c.id.clone())
                .collect();
            for id in &unused {
                s.clients.remove(id);
            }
            report.clients = unused.len() as u64;
            report
        })
    }
}
