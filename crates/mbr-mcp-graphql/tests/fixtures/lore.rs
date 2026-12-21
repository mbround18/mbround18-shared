//! The fixture schema for every test (T002): marked and unmarked fields, every return shape,
//! a recursive input with a custom scalar, and resolver call counters.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    clippy::use_self,
    reason = "a test fixture schema; the macros expand async resolvers"
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_graphql::{
    ComplexObject, Context, EmptySubscription, Enum, ID, InputObject, Interface, Object, Result,
    Schema, SimpleObject, Union, scalar,
};
use mbr_mcp_graphql::mcp;
use serde::{Deserialize, Serialize};

/// A point in time, as RFC 3339 text.
#[derive(Clone, Serialize, Deserialize)]
pub struct DateTime(pub String);
scalar!(DateTime, "DateTime", "A point in time, as RFC 3339 text.");

/// Where a lore entry comes from.
#[derive(Enum, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Told, not recorded.
    Myth,
    /// Recorded.
    History,
}

/// Who wrote an entry.
#[derive(SimpleObject, Clone)]
pub struct Author {
    pub name: String,
    pub joined: i32,
}

/// A lore entry.
#[derive(SimpleObject, Clone)]
#[graphql(complex)]
pub struct Entry {
    pub id: ID,
    pub title: String,
    pub kind: Kind,
    pub author: Author,
}

#[ComplexObject]
impl Entry {
    /// Entries like this one; needs an argument, so default selections skip it.
    async fn related(&self, first: i32) -> Vec<String> {
        vec![format!("{first}")]
    }
}

/// Anything with an ID.
#[derive(Interface)]
#[graphql(field(name = "id", ty = "&ID"))]
pub enum Node {
    Entry(Entry),
}

/// An item in the feed.
#[derive(Union)]
pub enum FeedItem {
    Entry(Entry),
    Author(Author),
}

/// Nothing to select without an argument.
pub struct Locked;

#[Object]
impl Locked {
    async fn secret(&self, key: String) -> String {
        key
    }
}

/// A new entry.
#[derive(InputObject)]
pub struct NewEntry {
    /// The entry's title.
    pub title: String,
    #[graphql(default_with = "Kind::Myth")]
    pub kind: Kind,
    /// When it happened.
    pub at: Option<DateTime>,
    /// Free-form labels.
    pub tags: Option<Vec<String>>,
    /// The entry this one follows.
    pub parent: Option<Box<NewEntry>>,
}

/// How often each resolver ran.
#[derive(Default)]
pub struct Calls {
    pub search: AtomicUsize,
    pub write: AtomicUsize,
}

impl Calls {
    pub fn total(&self) -> usize {
        self.search.load(Ordering::SeqCst) + self.write.load(Ordering::SeqCst)
    }
}

fn ana() -> Author {
    Author {
        name: "Ana".into(),
        joined: 2019,
    }
}

pub fn entries() -> Vec<Entry> {
    [
        ("1", "The Dragon of Vel", Kind::Myth),
        ("2", "Founding of Ashford", Kind::History),
        ("3", "Dragon's Tooth", Kind::Myth),
    ]
    .into_iter()
    .map(|(id, title, kind)| Entry {
        id: ID::from(id),
        title: title.into(),
        kind,
        author: ana(),
    })
    .collect()
}

pub struct Query;

#[Object]
impl Query {
    /// Search lore entries by title.
    #[graphql(directive = mcp::apply("lore:read".into(), None))]
    async fn search_lore(
        &self,
        ctx: &Context<'_>,
        #[graphql(desc = "Words to find in the title")] text: String,
        #[graphql(default = 10)] limit: i32,
        kind: Option<Kind>,
    ) -> Vec<Entry> {
        ctx.data_unchecked::<Arc<Calls>>()
            .search
            .fetch_add(1, Ordering::SeqCst);
        let text = text.to_lowercase();
        entries()
            .into_iter()
            .filter(|e| e.title.to_lowercase().contains(&text))
            .filter(|e| kind.is_none_or(|k| e.kind == k))
            .take(usize::try_from(limit).unwrap_or(0))
            .collect()
    }

    /// One entry by ID.
    #[graphql(directive = mcp::apply("lore:read".into(), None))]
    async fn entry(&self, id: ID) -> Result<Option<Entry>> {
        if id.as_str() == "error" {
            return Err("the archive is closed".into());
        }
        Ok(entries().into_iter().find(|e| e.id == id))
    }

    /// Anything by ID.
    #[graphql(directive = mcp::apply("lore:read".into(), None))]
    async fn node(&self, id: ID) -> Option<Node> {
        entries().into_iter().find(|e| e.id == id).map(Node::Entry)
    }

    /// The latest entries and authors.
    #[graphql(directive = mcp::apply("lore:read".into(), None))]
    async fn feed(&self) -> Vec<FeedItem> {
        vec![
            FeedItem::Entry(entries().remove(0)),
            FeedItem::Author(ana()),
        ]
    }

    /// A vault.
    #[graphql(directive = mcp::apply("vault:read".into(), None))]
    async fn opaque(&self) -> Locked {
        Locked
    }

    /// Liveness, not a tool.
    async fn health(&self) -> &'static str {
        "ok"
    }
}

pub struct Mutation;

#[Object]
impl Mutation {
    /// Add a lore entry.
    #[graphql(directive = mcp::apply("lore:write".into(), Some("a new lore entry".into())))]
    async fn write_lore(&self, ctx: &Context<'_>, entry: NewEntry) -> Entry {
        ctx.data_unchecked::<Arc<Calls>>()
            .write
            .fetch_add(1, Ordering::SeqCst);
        Entry {
            id: ID::from("4"),
            title: entry.title,
            kind: entry.kind,
            author: ana(),
        }
    }
}

pub type LoreSchema = Schema<Query, Mutation, EmptySubscription>;

/// The schema's SDL.
pub fn sdl() -> String {
    schema().0.sdl()
}

/// The schema and its counters.
pub fn schema() -> (LoreSchema, Arc<Calls>) {
    let calls = Arc::new(Calls::default());
    let schema = Schema::build(Query, Mutation, EmptySubscription)
        .data(Arc::clone(&calls))
        .finish();
    (schema, calls)
}
