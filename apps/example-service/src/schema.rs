//! The GraphQL schema: two queries, one mutation, one subscription. Its SDL is committed at
//! `packages/contracts/schema.graphql` and guarded by `tests/schema_contract.rs`.

use std::sync::Arc;

use async_graphql::{Context, ErrorExtensions as _, Object, Schema, SchemaBuilder, Subscription};
use axum::http::request::Parts;
use futures::Stream;
use mbr_auth_axum::{AuthState, CurrentPrincipal, Principal, PrincipalLayer};
use mbr_auth_core::{Session, SessionScope};
use mbr_errors::ApiError;
use mbr_flags::FlagStore;
use mbr_flags::axum::FlagsSnapshot;
use mbr_graphql_axum::{GraphqlApp, GraphqlError, RequestContext};

use crate::flags::ExampleFlags;

/// The signed-in user (defined in `example-contracts`, also served by `GET /api/me`).
pub use example_contracts::Me;

/// Query root.
pub struct Query;

// async-graphql requires async resolvers on `#[Object]`.
#[allow(clippy::unused_async, clippy::unused_async_trait_impl)]
#[Object]
impl Query {
    /// The `greeting` flag, read from this request's snapshot.
    async fn greeting(&self, ctx: &Context<'_>) -> async_graphql::Result<String> {
        Ok(ctx.data::<FlagsSnapshot<ExampleFlags>>()?.greeting.clone())
    }

    /// The signed-in user. `null` when login is off; with login on and no session, `null` plus
    /// an `UNAUTHENTICATED` error.
    async fn me(&self, ctx: &Context<'_>) -> async_graphql::Result<Option<Me>> {
        resolve_me(
            ctx.data_opt::<CurrentPrincipal>(),
            ctx.data_opt::<Arc<Session>>(),
        )
        .map_err(|e| e.extend())
    }
}

/// `me` from the request's principal and session: `None` without a principal (login off, no
/// `PrincipalLayer`), the user for a full session, `unauthenticated` (401) for anyone else and
/// `insufficient_scope` (403) for a credential-management session, as `GET /api/me` answers.
fn resolve_me(
    principal: Option<&CurrentPrincipal>,
    session: Option<&Arc<Session>>,
) -> Result<Option<Me>, ApiError> {
    let Some(CurrentPrincipal(principal)) = principal else {
        return Ok(None);
    };
    match (principal.as_ref(), session) {
        (Principal::Session(_), Some(session)) if session.scope == SessionScope::Full => {
            Ok(Some(crate::auth::me_from_session(session)))
        }
        (Principal::Session(_), Some(_)) => Err(ApiError::forbidden(
            "insufficient_scope",
            "this session may only manage credentials",
        )),
        _ => Err(ApiError::unauthorized(
            "unauthenticated",
            "authentication required",
        )),
    }
}

/// Copies the 006 [`CurrentPrincipal`] and the resolved session (both put in the request
/// extensions by [`PrincipalLayer`]) into each operation's data. Supplies data only; `me`
/// decides.
#[derive(Debug, Clone, Copy, Default)]
pub struct SessionContext;

impl RequestContext for SessionContext {
    fn extend(&self, parts: &Parts, req: async_graphql::Request) -> async_graphql::Request {
        let req = match parts.extensions.get::<CurrentPrincipal>() {
            Some(principal) => req.data(principal.clone()),
            None => req,
        };
        match parts.extensions.get::<Arc<Session>>() {
            Some(session) => req.data(Arc::clone(session)),
            None => req,
        }
    }
}

/// A note, echoed back by `setNote` (defined in `example-contracts`, exported to TypeScript).
pub use example_contracts::Note;

/// Mutation root.
pub struct Mutation;

#[Object]
impl Mutation {
    /// Echo a note (the example keeps no state).
    async fn set_note(&self, text: String, #[graphql(default)] pinned: bool) -> Note {
        Note { text, pinned }
    }
}

/// Subscription root.
pub struct SubscriptionRoot;

#[Subscription(name = "Subscription")]
impl SubscriptionRoot {
    /// `1..=n`, then complete.
    async fn ticks(&self, #[graphql(default = 3)] n: i32) -> impl Stream<Item = i32> {
        futures::stream::iter(1..=n)
    }
}

/// The schema type.
pub type ExampleSchema = Schema<Query, Mutation, SubscriptionRoot>;

/// The schema builder, before hardening.
#[must_use]
pub fn builder() -> SchemaBuilder<Query, Mutation, SubscriptionRoot> {
    Schema::build(Query, Mutation, SubscriptionRoot)
}

/// The SDL that `export-schema` writes and the contract test compares.
#[must_use]
pub fn sdl() -> String {
    builder().finish().sdl()
}

/// `POST`/`GET /graphql` plus `GET /graphql/schema-hash`, with each operation reading the
/// request's flags snapshot. Login off: `me` is `null` (see [`router_with_auth`]).
///
/// # Errors
/// [`GraphqlError::Config`] for an invalid `GRAPHQL_*` variable.
pub fn router(flags: Arc<FlagStore<ExampleFlags>>) -> Result<axum::Router, GraphqlError> {
    router_with_auth(flags, None)
}

/// [`router`], plus, when `auth` is given, the 006 [`PrincipalLayer`] around it and
/// [`SessionContext`] in every operation, so `me` answers from the session cookie.
///
/// The layer never rejects: anonymous operations still run (`greeting` stays public), and `me`
/// reports `unauthenticated` as a GraphQL error, which `@mbround18/api-client` turns into the
/// sign-in redirect.
///
/// # Errors
/// As [`router`].
pub fn router_with_auth(
    flags: Arc<FlagStore<ExampleFlags>>,
    auth: Option<&AuthState>,
) -> Result<axum::Router, GraphqlError> {
    let app = GraphqlApp::builder(builder())
        .schema_hash(env!("CONTRACT_SDL_HASH"))
        .flags(flags)
        .request_context(SessionContext)
        .finish()?
        .router();
    Ok(match auth {
        Some(auth) => app.layer(PrincipalLayer::new(auth.clone())),
        None => app,
    })
}
