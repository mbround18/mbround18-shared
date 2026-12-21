//! GraphQL (feature `graphql`, research R19): [`GrantContext`] puts the verified caller in each
//! operation's data, and [`ScopeGuard`] refuses fields the caller's scopes don't cover.

use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock};

use async_graphql::{Context, ErrorExtensions, Guard, Request};
use axum::http::request::Parts;

use crate::model::GrantIdentity;

/// Copies the [`GrantIdentity`] a bearer layer inserted into the operation's data:
/// `GraphqlApp::builder(schema).request_context(GrantContext)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct GrantContext;

impl mbr_graphql_axum::RequestContext for GrantContext {
    fn extend(&self, parts: &Parts, req: Request) -> Request {
        match parts.extensions.get::<GrantIdentity>() {
            Some(who) => req.data(who.clone()),
            None => req,
        }
    }
}

fn registry() -> &'static Mutex<BTreeSet<String>> {
    static R: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(BTreeSet::new()))
}

/// A field guard: `#[graphql(guard = "ScopeGuard::new(\"lore:read\")")]`.
///
/// A refusal is a field error with `extensions.code = "INSUFFICIENT_SCOPE"` and `extensions.scopes`; other fields
/// still resolve. No caller: `UNAUTHENTICATED`.
#[derive(Debug, Clone)]
pub struct ScopeGuard {
    scope: String,
}

impl ScopeGuard {
    /// Require `scope` (inclusion applied).
    #[must_use]
    pub fn new(scope: impl Into<String>) -> Self {
        let scope = scope.into();
        if let Ok(mut r) = registry().lock() {
            r.insert(scope.clone());
        }
        Self { scope }
    }

    /// Every scope a `ScopeGuard` in this process has named so far. Run a test operation over
    /// the guarded fields, then check each is in the catalogue.
    #[must_use]
    pub fn declared() -> BTreeSet<String> {
        registry().lock().map_or_default(|r| r.clone())
    }
}

fn denied(code: &'static str, message: &'static str, scope: &str) -> async_graphql::Error {
    crate::metrics::add("mbr_authz.scope_denials", &[("surface", "graphql")]);
    tracing::debug!(surface = "graphql", outcome = "denied", "authz.scope_check");
    async_graphql::Error::new(message).extend_with(|_, e| {
        e.set("code", code);
        e.set("scopes", vec![scope.to_owned()]);
    })
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "the check needs only the operation data"
)]
impl Guard for ScopeGuard {
    async fn check(&self, ctx: &Context<'_>) -> async_graphql::Result<()> {
        let Some(who) = ctx.data_opt::<GrantIdentity>() else {
            return Err(denied(
                "UNAUTHENTICATED",
                "sign in to see this field",
                &self.scope,
            ));
        };
        if !who.catalog.contains(&self.scope) {
            tracing::error!(scope = %self.scope, "ScopeGuard names a scope the authorization server does not declare");
            return Err(denied(
                "INSUFFICIENT_SCOPE",
                "insufficient scope",
                &self.scope,
            ));
        }
        if who.has(&self.scope) {
            Ok(())
        } else {
            Err(denied(
                "INSUFFICIENT_SCOPE",
                "insufficient scope",
                &self.scope,
            ))
        }
    }
}
