//! The [`GrantStore`] port. Every method that takes or rotates is atomic: two callers racing
//! on one code or refresh token must see exactly one success.

use std::future::Future;
use std::time::{Duration, SystemTime};

use futures::future::BoxFuture;
use mbr_auth_core::{StoreError, TokenHash};
use url::Url;

use crate::model::{
    AuthorizationRequest, Client, Code, EndReason, Grant, GrantSummary, TokenRecord,
};
use crate::scopes::ScopeSet;

/// The result of [`GrantStore::take_code`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeTake {
    /// First use: the code, now marked consumed.
    Fresh(Box<Code>),
    /// Already consumed: the grant it started, which the caller must end.
    Consumed {
        /// The grant.
        grant_id: String,
    },
    /// No such code.
    Unknown,
}

/// The result of [`GrantStore::rotate_refresh`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rotation {
    /// The old token was current: replaced; the grant after any narrowing.
    Rotated(Box<Grant>),
    /// The old token was already rotated: the caller must end this grant.
    Reused {
        /// The grant.
        grant_id: String,
    },
    /// No such token, or its grant has ended.
    Unknown,
}

/// What [`GrantStore::sweep`] removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepPolicy {
    /// End grants unused for longer than this.
    pub idle_limit: Duration,
    /// End grants older than this, when set.
    pub max_lifetime: Option<Duration>,
    /// Delete dynamic clients that never got a grant after this long.
    pub unused_client_after: Duration,
    /// Keep ended grants (and their token rows, for reuse detection) this long before deleting.
    pub keep_ended: Duration,
}

/// What a sweep removed or ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// Expired pending requests deleted.
    pub requests: u64,
    /// Expired codes deleted.
    pub codes: u64,
    /// Expired access tokens deleted.
    pub tokens: u64,
    /// Grants ended as idle or past their maximum lifetime.
    pub grants_ended: u64,
    /// Long-ended grants deleted with their tokens.
    pub grants_deleted: u64,
    /// Unused clients deleted.
    pub clients: u64,
}

/// Storage for clients, pending requests, grants, codes and tokens.
pub trait GrantStore: Send + Sync + 'static {
    /// Insert or replace a client.
    fn put_client(&self, client: &Client) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// A client by ID.
    fn client(&self, id: &str) -> impl Future<Output = Result<Option<Client>, StoreError>> + Send;
    /// Insert a pending request.
    fn put_request(
        &self,
        request: &AuthorizationRequest,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// A pending request, left in place (for the consent page).
    fn peek_request(
        &self,
        id: &str,
    ) -> impl Future<Output = Result<Option<AuthorizationRequest>, StoreError>> + Send;
    /// Remove and return a pending request; a second call returns `None`.
    fn take_request(
        &self,
        id: &str,
    ) -> impl Future<Output = Result<Option<AuthorizationRequest>, StoreError>> + Send;
    /// Insert a new grant and its code together.
    fn create_grant(
        &self,
        grant: &Grant,
        code: &Code,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Mark a code consumed and return it; see [`CodeTake`].
    fn take_code(
        &self,
        hash: &TokenHash,
        now: SystemTime,
    ) -> impl Future<Output = Result<CodeTake, StoreError>> + Send;
    /// Store a grant's first access and refresh tokens.
    fn issue(
        &self,
        access: &TokenRecord,
        refresh: &TokenRecord,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Replace the current refresh token `old` with `refresh` and add `access`, narrowing the
    /// grant to `narrow` when given; see [`Rotation`]. Atomic.
    fn rotate_refresh(
        &self,
        old: &TokenHash,
        access: &TokenRecord,
        refresh: &TokenRecord,
        narrow: Option<&ScopeSet>,
        now: SystemTime,
    ) -> impl Future<Output = Result<Rotation, StoreError>> + Send;
    /// An access token and its grant (ended or not).
    fn access(
        &self,
        hash: &TokenHash,
    ) -> impl Future<Output = Result<Option<(TokenRecord, Grant)>, StoreError>> + Send;
    /// The grant of any token, current, rotated or expired.
    fn token_grant(
        &self,
        hash: &TokenHash,
    ) -> impl Future<Output = Result<Option<String>, StoreError>> + Send;
    /// A grant by ID (ended or not).
    fn grant(&self, id: &str) -> impl Future<Output = Result<Option<Grant>, StoreError>> + Send;
    /// The active grant of this subject, client and resource, if any.
    fn active_grant_for(
        &self,
        subject: &str,
        client_id: &str,
        resource: &Url,
    ) -> impl Future<Output = Result<Option<Grant>, StoreError>> + Send;
    /// End a grant; no effect when already ended.
    fn end_grant(
        &self,
        id: &str,
        reason: EndReason,
        at: SystemTime,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Record use.
    fn touch_grant(
        &self,
        id: &str,
        at: SystemTime,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// A subject's active grants, newest first.
    fn grants_for(
        &self,
        subject: &str,
    ) -> impl Future<Output = Result<Vec<GrantSummary>, StoreError>> + Send;
    /// Delete what has expired and end what has lapsed.
    fn sweep(
        &self,
        now: SystemTime,
        policy: &SweepPolicy,
    ) -> impl Future<Output = Result<SweepReport, StoreError>> + Send;
}

type Fut<'a, T> = BoxFuture<'a, Result<T, StoreError>>;

/// The object-safe form the server holds.
pub(crate) trait DynStore: Send + Sync + 'static {
    fn put_client<'a>(&'a self, client: &'a Client) -> Fut<'a, ()>;
    fn client<'a>(&'a self, id: &'a str) -> Fut<'a, Option<Client>>;
    fn put_request<'a>(&'a self, request: &'a AuthorizationRequest) -> Fut<'a, ()>;
    fn peek_request<'a>(&'a self, id: &'a str) -> Fut<'a, Option<AuthorizationRequest>>;
    fn take_request<'a>(&'a self, id: &'a str) -> Fut<'a, Option<AuthorizationRequest>>;
    fn create_grant<'a>(&'a self, grant: &'a Grant, code: &'a Code) -> Fut<'a, ()>;
    fn take_code<'a>(&'a self, hash: &'a TokenHash, now: SystemTime) -> Fut<'a, CodeTake>;
    fn issue<'a>(&'a self, access: &'a TokenRecord, refresh: &'a TokenRecord) -> Fut<'a, ()>;
    fn rotate_refresh<'a>(
        &'a self,
        old: &'a TokenHash,
        access: &'a TokenRecord,
        refresh: &'a TokenRecord,
        narrow: Option<&'a ScopeSet>,
        now: SystemTime,
    ) -> Fut<'a, Rotation>;
    fn access<'a>(&'a self, hash: &'a TokenHash) -> Fut<'a, Option<(TokenRecord, Grant)>>;
    fn token_grant<'a>(&'a self, hash: &'a TokenHash) -> Fut<'a, Option<String>>;
    fn grant<'a>(&'a self, id: &'a str) -> Fut<'a, Option<Grant>>;
    fn active_grant_for<'a>(
        &'a self,
        subject: &'a str,
        client_id: &'a str,
        resource: &'a Url,
    ) -> Fut<'a, Option<Grant>>;
    fn end_grant<'a>(&'a self, id: &'a str, reason: EndReason, at: SystemTime) -> Fut<'a, ()>;
    fn touch_grant<'a>(&'a self, id: &'a str, at: SystemTime) -> Fut<'a, ()>;
    fn grants_for<'a>(&'a self, subject: &'a str) -> Fut<'a, Vec<GrantSummary>>;
    fn sweep<'a>(&'a self, now: SystemTime, policy: &'a SweepPolicy) -> Fut<'a, SweepReport>;
}

impl<T: GrantStore> DynStore for T {
    fn put_client<'a>(&'a self, client: &'a Client) -> Fut<'a, ()> {
        Box::pin(GrantStore::put_client(self, client))
    }
    fn client<'a>(&'a self, id: &'a str) -> Fut<'a, Option<Client>> {
        Box::pin(GrantStore::client(self, id))
    }
    fn put_request<'a>(&'a self, request: &'a AuthorizationRequest) -> Fut<'a, ()> {
        Box::pin(GrantStore::put_request(self, request))
    }
    fn peek_request<'a>(&'a self, id: &'a str) -> Fut<'a, Option<AuthorizationRequest>> {
        Box::pin(GrantStore::peek_request(self, id))
    }
    fn take_request<'a>(&'a self, id: &'a str) -> Fut<'a, Option<AuthorizationRequest>> {
        Box::pin(GrantStore::take_request(self, id))
    }
    fn create_grant<'a>(&'a self, grant: &'a Grant, code: &'a Code) -> Fut<'a, ()> {
        Box::pin(GrantStore::create_grant(self, grant, code))
    }
    fn take_code<'a>(&'a self, hash: &'a TokenHash, now: SystemTime) -> Fut<'a, CodeTake> {
        Box::pin(GrantStore::take_code(self, hash, now))
    }
    fn issue<'a>(&'a self, access: &'a TokenRecord, refresh: &'a TokenRecord) -> Fut<'a, ()> {
        Box::pin(GrantStore::issue(self, access, refresh))
    }
    fn rotate_refresh<'a>(
        &'a self,
        old: &'a TokenHash,
        access: &'a TokenRecord,
        refresh: &'a TokenRecord,
        narrow: Option<&'a ScopeSet>,
        now: SystemTime,
    ) -> Fut<'a, Rotation> {
        Box::pin(GrantStore::rotate_refresh(
            self, old, access, refresh, narrow, now,
        ))
    }
    fn access<'a>(&'a self, hash: &'a TokenHash) -> Fut<'a, Option<(TokenRecord, Grant)>> {
        Box::pin(GrantStore::access(self, hash))
    }
    fn token_grant<'a>(&'a self, hash: &'a TokenHash) -> Fut<'a, Option<String>> {
        Box::pin(GrantStore::token_grant(self, hash))
    }
    fn grant<'a>(&'a self, id: &'a str) -> Fut<'a, Option<Grant>> {
        Box::pin(GrantStore::grant(self, id))
    }
    fn active_grant_for<'a>(
        &'a self,
        subject: &'a str,
        client_id: &'a str,
        resource: &'a Url,
    ) -> Fut<'a, Option<Grant>> {
        Box::pin(GrantStore::active_grant_for(
            self, subject, client_id, resource,
        ))
    }
    fn end_grant<'a>(&'a self, id: &'a str, reason: EndReason, at: SystemTime) -> Fut<'a, ()> {
        Box::pin(GrantStore::end_grant(self, id, reason, at))
    }
    fn touch_grant<'a>(&'a self, id: &'a str, at: SystemTime) -> Fut<'a, ()> {
        Box::pin(GrantStore::touch_grant(self, id, at))
    }
    fn grants_for<'a>(&'a self, subject: &'a str) -> Fut<'a, Vec<GrantSummary>> {
        Box::pin(GrantStore::grants_for(self, subject))
    }
    fn sweep<'a>(&'a self, now: SystemTime, policy: &'a SweepPolicy) -> Fut<'a, SweepReport> {
        Box::pin(GrantStore::sweep(self, now, policy))
    }
}
