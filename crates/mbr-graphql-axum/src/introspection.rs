//! With introspection off, async-graphql answers `__schema` / `__type` with `null` and no
//! error. This extension refuses such documents at parse time instead, so the client gets
//! `INTROSPECTION_DISABLED`.

use std::collections::HashSet;
use std::sync::Arc;

use async_graphql::extensions::{Extension, ExtensionContext, ExtensionFactory, NextParseQuery};
use async_graphql::parser::types::{ExecutableDocument, Selection, SelectionSet};
use async_graphql::{ServerError, ServerResult, Variables};

pub(crate) const MESSAGE: &str = "Introspection is disabled.";

pub(crate) struct Refuse;

impl ExtensionFactory for Refuse {
    fn create(&self) -> Arc<dyn Extension> {
        Arc::new(Self)
    }
}

#[async_trait::async_trait]
impl Extension for Refuse {
    async fn parse_query(
        &self,
        ctx: &ExtensionContext<'_>,
        query: &str,
        variables: &Variables,
        next: NextParseQuery<'_>,
    ) -> ServerResult<ExecutableDocument> {
        let doc = next.run(ctx, query, variables).await?;
        if asks_introspection(&doc) {
            return Err(ServerError::new(MESSAGE, None));
        }
        Ok(doc)
    }
}

/// Any operation selecting `__schema` or `__type` at the root, directly or through fragments.
fn asks_introspection(doc: &ExecutableDocument) -> bool {
    let mut seen = HashSet::new();
    doc.operations
        .iter()
        .any(|(_, op)| root_has(doc, &op.node.selection_set.node, &mut seen))
}

fn root_has<'a>(
    doc: &'a ExecutableDocument,
    set: &'a SelectionSet,
    seen: &mut HashSet<&'a str>,
) -> bool {
    set.items.iter().any(|sel| match &sel.node {
        Selection::Field(f) => matches!(f.node.name.node.as_str(), "__schema" | "__type"),
        Selection::InlineFragment(fr) => root_has(doc, &fr.node.selection_set.node, seen),
        Selection::FragmentSpread(sp) => {
            let name = sp.node.fragment_name.node.as_str();
            seen.insert(name)
                && doc
                    .fragments
                    .get(&sp.node.fragment_name.node)
                    .is_some_and(|fr| root_has(doc, &fr.node.selection_set.node, seen))
        }
    })
}
