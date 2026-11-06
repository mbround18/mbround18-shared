//! The GraphQL schema: one query, one mutation, one subscription. Its SDL is committed at
//! `packages/contracts/schema.graphql` and guarded by `tests/schema_contract.rs`.

use std::sync::Arc;

use async_graphql::{Context, Object, Schema, SchemaBuilder, SimpleObject, Subscription};
use futures::Stream;
use mbr_flags::FlagStore;
use mbr_flags::axum::FlagsSnapshot;
use mbr_graphql_axum::{GraphqlApp, GraphqlError};

use crate::flags::ExampleFlags;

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
}

/// A note, echoed back by `setNote`.
#[derive(SimpleObject)]
pub struct Note {
    /// The note's text.
    pub text: String,
    /// Whether it is pinned.
    pub pinned: bool,
}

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
/// request's flags snapshot.
///
/// # Errors
/// [`GraphqlError::Config`] for an invalid `GRAPHQL_*` variable.
pub fn router(flags: Arc<FlagStore<ExampleFlags>>) -> Result<axum::Router, GraphqlError> {
    Ok(GraphqlApp::builder(builder())
        .schema_hash(env!("CONTRACT_SDL_HASH"))
        .flags(flags)
        .finish()?
        .router())
}
