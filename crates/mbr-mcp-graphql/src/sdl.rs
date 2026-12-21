//! A parsed SDL, indexed by type name, with the root types resolved (research R2).

use std::collections::HashMap;

use async_graphql_parser::types::{
    BaseType, ConstDirective, FieldDefinition, InputValueDefinition, Type, TypeDefinition,
    TypeKind, TypeSystemDefinition,
};
use async_graphql_parser::{Positioned, parse_schema};

use crate::directive;
use crate::error::SurfaceError;

/// The built-in scalars.
pub(crate) const BUILTIN_SCALARS: [&str; 5] = ["Int", "Float", "String", "Boolean", "ID"];

/// The upload scalar's name (async-graphql and the multipart spec).
pub(crate) const UPLOAD: &str = "Upload";

pub(crate) struct Index {
    types: HashMap<String, TypeDefinition>,
    pub(crate) query: Option<String>,
    pub(crate) mutation: Option<String>,
    pub(crate) subscription: Option<String>,
}

/// A raw `@mcp` mark, before validation.
pub(crate) struct Mark {
    pub(crate) scope: Option<String>,
    pub(crate) writes: Option<String>,
}

impl Index {
    pub(crate) fn parse(sdl: &str) -> Result<Self, SurfaceError> {
        let doc = parse_schema(sdl).map_err(|e| SurfaceError::Parse(e.to_string()))?;
        let mut types: HashMap<String, TypeDefinition> = HashMap::new();
        let (mut query, mut mutation, mut subscription) = (None, None, None);
        for def in doc.definitions {
            match def {
                TypeSystemDefinition::Schema(s) => {
                    let s = s.node;
                    query = query.or_else(|| s.query.map(|n| n.node.to_string()));
                    mutation = mutation.or_else(|| s.mutation.map(|n| n.node.to_string()));
                    subscription =
                        subscription.or_else(|| s.subscription.map(|n| n.node.to_string()));
                }
                TypeSystemDefinition::Type(t) => {
                    let t = t.node;
                    let name = t.name.node.to_string();
                    if let Some(existing) = types.get_mut(&name) {
                        merge(existing, t);
                    } else {
                        types.insert(name, t);
                    }
                }
                TypeSystemDefinition::Directive(_) => {}
            }
        }
        let default = |name: &str, set: Option<String>| {
            set.or_else(|| types.contains_key(name).then(|| name.to_owned()))
        };
        Ok(Self {
            query: default("Query", query),
            mutation: default("Mutation", mutation),
            subscription: default("Subscription", subscription),
            types,
        })
    }

    pub(crate) fn get(&self, name: &str) -> Option<&TypeDefinition> {
        self.types.get(name)
    }

    /// Whether `name` is a built-in scalar or a defined type.
    pub(crate) fn knows(&self, name: &str) -> bool {
        BUILTIN_SCALARS.contains(&name) || self.types.contains_key(name)
    }

    /// The fields of an object or interface type, in SDL order.
    pub(crate) fn fields(&self, name: &str) -> &[Positioned<FieldDefinition>] {
        match self.types.get(name).map(|t| &t.kind) {
            Some(TypeKind::Object(o)) => &o.fields,
            Some(TypeKind::Interface(i)) => &i.fields,
            _ => &[],
        }
    }

    /// Object types in SDL-independent, sorted order (for classification of non-root marks).
    pub(crate) fn object_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .types
            .iter()
            .filter(|(_, t)| matches!(t.kind, TypeKind::Object(_) | TypeKind::Interface(_)))
            .map(|(n, _)| n.as_str())
            .collect();
        names.sort_unstable();
        names
    }
}

fn merge(existing: &mut TypeDefinition, ext: TypeDefinition) {
    match (&mut existing.kind, ext.kind) {
        (TypeKind::Object(a), TypeKind::Object(b)) => a.fields.extend(b.fields),
        (TypeKind::Interface(a), TypeKind::Interface(b)) => a.fields.extend(b.fields),
        (TypeKind::InputObject(a), TypeKind::InputObject(b)) => a.fields.extend(b.fields),
        (TypeKind::Enum(a), TypeKind::Enum(b)) => a.values.extend(b.values),
        (TypeKind::Union(a), TypeKind::Union(b)) => a.members.extend(b.members),
        _ => {}
    }
    existing.directives.extend(ext.directives);
}

/// The innermost named type.
pub(crate) fn named(ty: &Type) -> &str {
    match &ty.base {
        BaseType::Named(n) => n.as_str(),
        BaseType::List(inner) => named(inner),
    }
}

pub(crate) const fn is_list(ty: &Type) -> bool {
    matches!(ty.base, BaseType::List(_))
}

/// Non-null with no default: the caller must send it.
pub(crate) const fn is_required(arg: &InputValueDefinition) -> bool {
    !arg.ty.node.nullable && arg.default_value.is_none()
}

pub(crate) fn has_directive(directives: &[Positioned<ConstDirective>], name: &str) -> bool {
    directives.iter().any(|d| d.node.name.node.as_str() == name)
}

/// The `@mcp` mark on a field, if any.
pub(crate) fn mark(field: &FieldDefinition) -> Option<Mark> {
    let d = field
        .directives
        .iter()
        .find(|d| d.node.name.node.as_str() == directive::NAME)?;
    let text = |name: &str| {
        d.node.get_argument(name).and_then(|v| match &v.node {
            async_graphql_value::ConstValue::String(s) => Some(s.clone()),
            _ => None,
        })
    };
    Some(Mark {
        scope: text("scope"),
        writes: text("writes"),
    })
}

/// Every upload argument of `args`, as dotted paths, through input objects.
pub(crate) fn upload_paths(
    index: &Index,
    args: &[Positioned<InputValueDefinition>],
) -> Vec<String> {
    fn walk(
        index: &Index,
        args: &[Positioned<InputValueDefinition>],
        prefix: &str,
        seen: &mut Vec<String>,
        out: &mut Vec<String>,
    ) {
        for arg in args {
            let path = if prefix.is_empty() {
                arg.node.name.node.to_string()
            } else {
                format!("{prefix}.{}", arg.node.name.node)
            };
            let ty = named(&arg.node.ty.node);
            if ty == UPLOAD {
                out.push(path);
            } else if let Some(TypeKind::InputObject(o)) = index.get(ty).map(|t| &t.kind)
                && !seen.iter().any(|s| s == ty)
            {
                seen.push(ty.to_owned());
                walk(index, &o.fields, &path, seen, out);
                seen.pop();
            }
        }
    }
    let mut out = Vec::new();
    walk(index, args, "", &mut Vec::new(), &mut out);
    out
}

/// `searchLore` → `search_lore`, `getHTTPStatus` → `get_http_status` (research R3).
pub(crate) fn snake_case(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (i, &c) in chars.iter().enumerate() {
        if c.is_uppercase() {
            let prev = i.checked_sub(1).map(|p| chars[p]);
            let next = chars.get(i + 1);
            let boundary = prev.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit())
                || (prev.is_some_and(char::is_uppercase) && next.is_some_and(|n| n.is_lowercase()));
            if boundary && !out.ends_with('_') {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::snake_case;

    #[test]
    fn snake_cases() {
        for (from, to) in [
            ("searchLore", "search_lore"),
            ("getHTTPStatus2", "get_http_status2"),
            ("entry", "entry"),
            ("HTTPServer", "http_server"),
            ("already_snake", "already_snake"),
            ("v2Items", "v2_items"),
        ] {
            assert_eq!(snake_case(from), to, "{from}");
        }
    }
}
