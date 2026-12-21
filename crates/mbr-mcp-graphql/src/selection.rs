//! Default selection sets (research R5): scalars and enums, one level of nested objects,
//! never a field that needs an argument.

use async_graphql_parser::Positioned;
use async_graphql_parser::types::{FieldDefinition, TypeKind};

use crate::sdl::{Index, is_required, named};

/// What a tool selects from its field's result.
pub(crate) struct Selection {
    /// The text inside the braces; empty for a scalar or enum result.
    pub(crate) text: String,
    /// Nothing else could be selected, so only `__typename` is.
    pub(crate) typename_only: bool,
}

enum Kind {
    Leaf,
    Composite,
    Union,
}

fn kind(index: &Index, name: &str) -> Kind {
    match index.get(name).map(|t| &t.kind) {
        Some(TypeKind::Object(_) | TypeKind::Interface(_)) => Kind::Composite,
        Some(TypeKind::Union(_)) => Kind::Union,
        _ => Kind::Leaf,
    }
}

fn needs_argument(f: &FieldDefinition) -> bool {
    f.arguments.iter().any(|a| is_required(&a.node))
}

fn leaves(index: &Index, fields: &[Positioned<FieldDefinition>]) -> Vec<String> {
    fields
        .iter()
        .map(|f| &f.node)
        .filter(|f| !needs_argument(f) && matches!(kind(index, named(&f.ty.node)), Kind::Leaf))
        .map(|f| f.name.node.to_string())
        .collect()
}

fn is_interface(index: &Index, name: &str) -> bool {
    matches!(
        index.get(name).map(|t| &t.kind),
        Some(TypeKind::Interface(_))
    )
}

pub(crate) fn default_selection(index: &Index, return_type: &str) -> Selection {
    let mut parts: Vec<String> = Vec::new();
    match kind(index, return_type) {
        Kind::Leaf => {
            return Selection {
                text: String::new(),
                typename_only: false,
            };
        }
        Kind::Union => parts.push("__typename".into()),
        Kind::Composite => {
            if is_interface(index, return_type) {
                parts.push("__typename".into());
            }
            for f in index.fields(return_type).iter().map(|f| &f.node) {
                if needs_argument(f) {
                    continue;
                }
                let ty = named(&f.ty.node);
                let name = f.name.node.to_string();
                match kind(index, ty) {
                    Kind::Leaf => parts.push(name),
                    Kind::Union => parts.push(format!("{name} {{ __typename }}")),
                    Kind::Composite => {
                        let mut inner = leaves(index, index.fields(ty));
                        if is_interface(index, ty) {
                            inner.insert(0, "__typename".into());
                        }
                        if !inner.is_empty() {
                            parts.push(format!("{name} {{ {} }}", inner.join(" ")));
                        }
                    }
                }
            }
        }
    }
    if parts.is_empty() {
        return Selection {
            text: "__typename".into(),
            typename_only: true,
        };
    }
    Selection {
        text: parts.join(" "),
        typename_only: false,
    }
}
