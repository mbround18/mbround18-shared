//! Input schemas from GraphQL arguments (research R4).

use std::collections::HashMap;

use async_graphql_parser::Positioned;
use async_graphql_parser::types::{BaseType, InputValueDefinition, Type, TypeKind};
use serde_json::{Map, Value, json};

use crate::sdl::{Index, has_directive, is_required};

pub(crate) struct InputOptions<'a> {
    pub(crate) scalars: &'a HashMap<String, Value>,
    pub(crate) max_depth: usize,
}

/// The tool's input schema: one property per argument.
pub(crate) fn arguments_schema(
    index: &Index,
    args: &[Positioned<InputValueDefinition>],
    opts: &InputOptions<'_>,
) -> Map<String, Value> {
    let mut schema = object(index, args, opts, &mut Vec::new());
    mbr_mcp_core::schema::compact_value(&mut schema);
    match schema {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn object(
    index: &Index,
    fields: &[Positioned<InputValueDefinition>],
    opts: &InputOptions<'_>,
    path: &mut Vec<String>,
) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for f in fields {
        let f = &f.node;
        let name = f.name.node.to_string();
        let mut prop = type_schema(index, &f.ty.node, opts, path);
        if let Value::Object(p) = &mut prop {
            if let Some(d) = &f.description {
                let joined = p.get("description").and_then(Value::as_str).map_or_else(
                    || d.node.clone(),
                    |own| format!("{}. {own}", d.node.trim_end_matches('.')),
                );
                p.insert("description".into(), Value::String(joined));
            }
            if let Some(default) = &f.default_value
                && let Ok(v) = default.node.clone().into_json()
            {
                p.insert("default".into(), v);
            }
        }
        if is_required(f) {
            required.push(Value::String(name.clone()));
        }
        properties.insert(name, prop);
    }
    let mut out =
        json!({ "type": "object", "properties": properties, "additionalProperties": false });
    if !required.is_empty() {
        out["required"] = Value::Array(required);
    }
    out
}

fn type_schema(index: &Index, ty: &Type, opts: &InputOptions<'_>, path: &mut Vec<String>) -> Value {
    match &ty.base {
        BaseType::List(inner) => {
            json!({ "type": "array", "items": type_schema(index, inner, opts, path) })
        }
        BaseType::Named(n) => named_schema(index, n.as_str(), opts, path),
    }
}

fn named_schema(
    index: &Index,
    name: &str,
    opts: &InputOptions<'_>,
    path: &mut Vec<String>,
) -> Value {
    match name {
        "Int" => return json!({ "type": "integer" }),
        "Float" => return json!({ "type": "number" }),
        "String" | "ID" => return json!({ "type": "string" }),
        "Boolean" => return json!({ "type": "boolean" }),
        _ => {}
    }
    if let Some(mapped) = opts.scalars.get(name) {
        return mapped.clone();
    }
    let Some(def) = index.get(name) else {
        return json!({ "type": "string" });
    };
    let description = def.description.as_ref().map(|d| d.node.clone());
    match &def.kind {
        TypeKind::Enum(e) => {
            let values: Vec<Value> = e
                .values
                .iter()
                .map(|v| Value::String(v.node.value.node.to_string()))
                .collect();
            let notes: Vec<String> =
                e.values
                    .iter()
                    .filter_map(|v| {
                        v.node.description.as_ref().map(|d| {
                            format!("{}: {}", v.node.value.node, d.node.trim_end_matches('.'))
                        })
                    })
                    .collect();
            let mut out = json!({ "type": "string", "enum": values });
            let text = match (description, notes.is_empty()) {
                (Some(d), true) => Some(d),
                (Some(d), false) => Some(format!("{d} ({})", notes.join("; "))),
                (None, false) => Some(notes.join("; ")),
                (None, true) => None,
            };
            if let Some(t) = text {
                out["description"] = Value::String(t);
            }
            out
        }
        TypeKind::InputObject(o) => {
            if path.len() >= opts.max_depth || path.iter().any(|p| p == name) {
                return json!({
                    "type": "object",
                    "description": format!("{name} (nested too deep to describe)"),
                });
            }
            path.push(name.to_owned());
            let mut out = if has_directive(&def.directives, "oneOf") {
                let options: Vec<Value> = o
                    .fields
                    .iter()
                    .map(|f| object(index, std::slice::from_ref(f), opts, path))
                    .map(|mut v| {
                        if let Value::Object(m) = &mut v {
                            let key = m["properties"]
                                .as_object()
                                .and_then(|p| p.keys().next().cloned());
                            if let Some(k) = key {
                                m.insert("required".into(), json!([k]));
                            }
                        }
                        v
                    })
                    .collect();
                json!({ "oneOf": options })
            } else {
                object(index, &o.fields, opts, path)
            };
            path.pop();
            if let Some(d) = description {
                out["description"] = Value::String(d);
            }
            out
        }
        _ => {
            // A custom scalar (or a misused output type): a string with the type's description.
            let mut out = json!({ "type": "string" });
            if let Some(d) = description {
                out["description"] = Value::String(d);
            }
            out
        }
    }
}
