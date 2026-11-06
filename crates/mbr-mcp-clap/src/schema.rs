//! clap arguments as JSON Schema properties (research R2).

use std::any::TypeId;
use std::path::PathBuf;

use clap::{Arg, ArgAction};
use serde_json::{Map, Value, json};

/// JSON object, as used for schemas and tool arguments.
pub type JsonObject = Map<String, Value>;

/// The scalar type of an argument's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueType {
    /// Any string.
    String,
    /// A filesystem path (`PathBuf`): a string with `format: "path"`.
    Path,
    /// An integer, with the bounds of its Rust type where they fit in JSON comfortably.
    Integer {
        /// Smallest accepted value.
        min: Option<i64>,
        /// Largest accepted value.
        max: Option<i64>,
    },
    /// A floating-point number.
    Number,
    /// One of a fixed set of strings (visible possible values only).
    Enum(Vec<String>),
}

/// How an argument is spelled on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgKind {
    /// A flag with no value. `default` is the value when the flag is absent: `false` for
    /// `SetTrue`, `true` for `SetFalse`.
    Flag {
        /// The value when the flag is not given.
        default: bool,
    },
    /// A repeatable flag counted into an integer (`ArgAction::Count`).
    Count,
    /// One value.
    Value(ValueType),
    /// Several values (`ArgAction::Append` or `num_args` above one).
    Many(ValueType),
}

/// One argument of a tool, taken from clap's definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgSpec {
    /// The arg id: the JSON property name.
    pub id: String,
    /// `--long`, without the dashes.
    pub long: Option<String>,
    /// `-s`.
    pub short: Option<char>,
    /// How it is spelled and typed.
    pub kind: ArgKind,
    /// Required, with no default.
    pub required: bool,
    /// The default, typed for JSON.
    pub default: Option<Value>,
    /// Declared `global = true`.
    pub global: bool,
    /// Declared `last = true`: passed after `--`.
    pub last: bool,
    /// Position among positionals; `None` for options and flags.
    pub positional_index: Option<usize>,
    /// Visible possible values.
    pub possible: Vec<String>,
    /// Help text (`long_help` if set), without the env note.
    pub help: Option<String>,
    /// The env var clap would read. Never read through the bridge.
    pub env: Option<String>,
    /// Which command on the path defines it: 0 is the root, `n` the `n`th path element.
    pub level: usize,
}

impl ArgSpec {
    /// The spec for `arg`, or `None` for help/version and hidden args.
    #[must_use]
    pub fn from_arg(arg: &Arg, level: usize) -> Option<Self> {
        if arg.is_hide_set() {
            return None;
        }
        let action = arg.get_action();
        let kind = match action {
            ArgAction::Help | ArgAction::HelpShort | ArgAction::HelpLong | ArgAction::Version => {
                return None;
            }
            ArgAction::SetTrue => ArgKind::Flag { default: false },
            ArgAction::SetFalse => ArgKind::Flag { default: true },
            ArgAction::Count => ArgKind::Count,
            ArgAction::Append => ArgKind::Many(value_type(arg)),
            _ if arg.get_num_args().is_some_and(|n| n.max_values() > 1) => {
                ArgKind::Many(value_type(arg))
            }
            _ => ArgKind::Value(value_type(arg)),
        };
        let defaults = arg.get_default_values();
        let default = match &kind {
            ArgKind::Flag { default } => Some(Value::Bool(*default)),
            ArgKind::Value(vt) => defaults
                .first()
                .map(|d| typed_default(vt, &d.to_string_lossy())),
            ArgKind::Count | ArgKind::Many(_) => None,
        };
        let possible = match &kind {
            ArgKind::Value(ValueType::Enum(v)) | ArgKind::Many(ValueType::Enum(v)) => v.clone(),
            _ => Vec::new(),
        };
        Some(Self {
            id: arg.get_id().as_str().to_owned(),
            long: arg.get_long().map(str::to_owned),
            short: arg.get_short(),
            required: arg.is_required_set() && defaults.is_empty(),
            default,
            global: arg.is_global_set(),
            last: arg.is_last_set(),
            positional_index: arg
                .is_positional()
                .then(|| arg.get_index().unwrap_or(usize::MAX)),
            possible,
            help: arg
                .get_long_help()
                .or_else(|| arg.get_help())
                .map(|h| h.to_string().trim().to_owned())
                .filter(|h| !h.is_empty()),
            env: arg.get_env().map(|e| e.to_string_lossy().into_owned()),
            level,
            kind,
        })
    }

    /// The flag clap expects: `--long`, else `-s`, else `--<id>`.
    #[must_use]
    pub fn flag(&self) -> String {
        self.long.as_ref().map_or_else(
            || {
                self.short
                    .map_or_else(|| format!("--{}", self.id), |s| format!("-{s}"))
            },
            |l| format!("--{l}"),
        )
    }

    /// The JSON Schema for this argument's property.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut obj = match &self.kind {
            ArgKind::Flag { .. } => object([("type", "boolean".into())]),
            ArgKind::Count => object([("type", "integer".into()), ("minimum", 0.into())]),
            ArgKind::Value(vt) => type_json(vt),
            ArgKind::Many(vt) => object([
                ("type", "array".into()),
                ("items", Value::Object(type_json(vt))),
            ]),
        };
        let mut notes = Vec::new();
        if matches!(self.kind, ArgKind::Flag { default: true }) {
            // A `SetFalse` flag: the property is the resulting value, not the flag.
            notes.push(format!("false passes {}", self.flag()));
        }
        if let Some(e) = &self.env {
            notes.push(format!("env: {e}"));
        }
        let description = match (&self.help, notes.is_empty()) {
            (Some(h), true) => Some(h.clone()),
            (Some(h), false) => Some(format!("{h} ({})", notes.join("; "))),
            (None, false) => Some(format!("({})", notes.join("; "))),
            (None, true) => None,
        };
        if let Some(d) = description {
            obj.insert("description".into(), Value::String(d));
        }
        if let Some(d) = &self.default {
            obj.insert("default".into(), d.clone());
        }
        Value::Object(obj)
    }
}

fn object<const N: usize>(entries: [(&str, Value); N]) -> JsonObject {
    entries
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
}

/// `{"type":"object","properties":…,"required":[…],"additionalProperties":false}` for `args`;
/// `required` is left out when empty.
#[must_use]
pub(crate) fn to_json(args: &[ArgSpec]) -> JsonObject {
    let properties: JsonObject = args.iter().map(|a| (a.id.clone(), a.to_json())).collect();
    let required: Vec<Value> = args
        .iter()
        .filter(|a| a.required)
        .map(|a| Value::String(a.id.clone()))
        .collect();
    let mut schema = JsonObject::new();
    schema.insert("type".into(), "object".into());
    schema.insert("properties".into(), Value::Object(properties));
    if !required.is_empty() {
        schema.insert("required".into(), Value::Array(required));
    }
    schema.insert("additionalProperties".into(), Value::Bool(false));
    schema
}

fn type_json(vt: &ValueType) -> JsonObject {
    match vt {
        ValueType::String => object([("type", "string".into())]),
        ValueType::Path => object([("type", "string".into()), ("format", "path".into())]),
        ValueType::Number => object([("type", "number".into())]),
        ValueType::Enum(values) => object([("type", "string".into()), ("enum", json!(values))]),
        ValueType::Integer { min, max } => {
            let mut o = object([("type", "integer".into())]);
            if let Some(min) = min {
                o.insert("minimum".into(), (*min).into());
            }
            if let Some(max) = max {
                o.insert("maximum".into(), (*max).into());
            }
            o
        }
    }
}

fn typed_default(vt: &ValueType, raw: &str) -> Value {
    let parsed = match vt {
        ValueType::Integer { .. } => raw.parse::<i64>().ok().map(Value::from),
        ValueType::Number => raw
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number),
        ValueType::String | ValueType::Path | ValueType::Enum(_) => None,
    };
    parsed.unwrap_or_else(|| Value::String(raw.to_owned()))
}

fn value_type(arg: &Arg) -> ValueType {
    let possible: Vec<String> = arg
        .get_possible_values()
        .into_iter()
        .filter(|p| !p.is_hide_set())
        .map(|p| p.get_name().to_owned())
        .collect();
    if !possible.is_empty() {
        return ValueType::Enum(possible);
    }
    let id = arg.get_value_parser().type_id();
    let int = |min: Option<i64>, max: Option<i64>| ValueType::Integer { min, max };
    if id == TypeId::of::<u8>() {
        int(Some(0), Some(i64::from(u8::MAX)))
    } else if id == TypeId::of::<u16>() {
        int(Some(0), Some(i64::from(u16::MAX)))
    } else if [
        TypeId::of::<u32>(),
        TypeId::of::<u64>(),
        TypeId::of::<u128>(),
        TypeId::of::<usize>(),
    ]
    .into_iter()
    .any(|t| id == t)
    {
        int(Some(0), None)
    } else if id == TypeId::of::<i8>() {
        int(Some(i64::from(i8::MIN)), Some(i64::from(i8::MAX)))
    } else if id == TypeId::of::<i16>() {
        int(Some(i64::from(i16::MIN)), Some(i64::from(i16::MAX)))
    } else if [
        TypeId::of::<i32>(),
        TypeId::of::<i64>(),
        TypeId::of::<i128>(),
        TypeId::of::<isize>(),
    ]
    .into_iter()
    .any(|t| id == t)
    {
        int(None, None)
    } else if id == TypeId::of::<f32>() || id == TypeId::of::<f64>() {
        ValueType::Number
    } else if id == TypeId::of::<PathBuf>() {
        ValueType::Path
    } else {
        ValueType::String
    }
}
