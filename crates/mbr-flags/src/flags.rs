//! The `Flags` trait, flag values and the merge rules every source and the store share.

use std::collections::BTreeMap;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Number, Value};

/// A flags struct: `#[derive(Default, Serialize, Deserialize)] #[serde(default)]` with
/// `snake_case` fields. Each top-level field is one flag; its name is the flag name.
///
/// Implement it with [`impl_flags!`](crate::impl_flags).
pub trait Flags: Default + Serialize + DeserializeOwned + Send + Sync + 'static {}

/// `impl_flags!(MyFlags);` implements [`Flags`] for a struct that already derives
/// `Default`, `Serialize` and `Deserialize` (with `#[serde(default)]`).
#[macro_export]
macro_rules! impl_flags {
    ($($ty:ty),+ $(,)?) => {
        $(impl $crate::Flags for $ty {})+
    };
}

/// One flag value, as a source reports it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum FlagValue {
    /// `true` / `false`.
    Bool(bool),
    /// A signed integer.
    Int(i64),
    /// A float.
    Float(f64),
    /// A string.
    Str(String),
    /// A list (files and `MemSource` only).
    List(Vec<Self>),
    /// A table (files and `MemSource` only); replaces the whole nested value.
    Table(BTreeMap<String, Self>),
    /// `null` (files and `MemSource` only).
    Null,
}

impl From<Value> for FlagValue {
    fn from(v: Value) -> Self {
        match v {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(b),
            Value::Number(n) => n
                .as_i64()
                .map_or_else(|| Self::Float(n.as_f64().unwrap_or(f64::NAN)), Self::Int),
            Value::String(s) => Self::Str(s),
            Value::Array(a) => Self::List(a.into_iter().map(Self::from).collect()),
            Value::Object(o) => {
                Self::Table(o.into_iter().map(|(k, v)| (k, Self::from(v))).collect())
            }
        }
    }
}

impl From<FlagValue> for Value {
    fn from(v: FlagValue) -> Self {
        match v {
            FlagValue::Null => Self::Null,
            FlagValue::Bool(b) => Self::Bool(b),
            FlagValue::Int(i) => Self::Number(i.into()),
            FlagValue::Float(f) => Number::from_f64(f).map_or(Self::Null, Self::Number),
            FlagValue::Str(s) => Self::String(s),
            FlagValue::List(l) => Self::Array(l.into_iter().map(Self::from).collect()),
            FlagValue::Table(t) => {
                Self::Object(t.into_iter().map(|(k, v)| (k, Self::from(v))).collect())
            }
        }
    }
}

impl From<bool> for FlagValue {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}

impl From<i64> for FlagValue {
    fn from(i: i64) -> Self {
        Self::Int(i)
    }
}

impl From<f64> for FlagValue {
    fn from(f: f64) -> Self {
        Self::Float(f)
    }
}

impl From<&str> for FlagValue {
    fn from(s: &str) -> Self {
        Self::Str(s.to_owned())
    }
}

impl From<String> for FlagValue {
    fn from(s: String) -> Self {
        Self::Str(s)
    }
}

/// Top-level flag name → value: what one source contributes to a load.
pub type Partial = BTreeMap<String, FlagValue>;

/// The JSON kind of a flag, taken from the struct's `Default`. Decides how env strings parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FlagKind {
    /// `bool`.
    Bool,
    /// An integer.
    Int,
    /// A float.
    Float,
    /// A string.
    Str,
    /// A list, table or null: not addressable from env.
    Other,
}

impl FlagKind {
    fn of(v: &Value) -> Self {
        match v {
            Value::Bool(_) => Self::Bool,
            Value::Number(n) if n.is_f64() => Self::Float,
            Value::Number(_) => Self::Int,
            Value::String(_) => Self::Str,
            _ => Self::Other,
        }
    }
}

/// `F::default()` as a JSON object (empty when `F` does not serialise to one).
pub(crate) fn defaults<F: Flags>() -> Map<String, Value> {
    match serde_json::to_value(F::default()) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// Flag names and kinds of `F`, sorted by name (stable whether or not another crate in the
/// build enables `serde_json/preserve_order`).
#[must_use]
pub fn field_kinds<F: Flags>() -> Vec<(String, FlagKind)> {
    let mut kinds: Vec<_> = defaults::<F>()
        .iter()
        .map(|(k, v)| (k.clone(), FlagKind::of(v)))
        .collect();
    kinds.sort_by(|a, b| a.0.cmp(&b.0));
    kinds
}

/// Lay `partials` over `base` in order: later wins per top-level key; a nested table replaces
/// the whole nested value (no deep merge).
#[must_use]
pub fn merge(base: Value, partials: &[Partial]) -> Value {
    let mut map = match base {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    for p in partials {
        for (k, v) in p {
            map.insert(k.clone(), Value::from(v.clone()));
        }
    }
    Value::Object(map)
}

/// Top-level keys whose values differ between `old` and `new`, sorted.
#[must_use]
pub fn changed_fields(old: &Value, new: &Value) -> Vec<String> {
    let empty = Map::new();
    let o = old.as_object().unwrap_or(&empty);
    let n = new.as_object().unwrap_or(&empty);
    let mut out: Vec<String> = o
        .keys()
        .chain(n.keys())
        .filter(|k| o.get(*k) != n.get(*k))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[derive(Default, Serialize, Deserialize)]
    #[serde(default)]
    struct T {
        on: bool,
        n: i64,
        ratio: f64,
        name: String,
        nested: BTreeMap<String, i64>,
    }
    impl_flags!(T);

    #[test]
    fn kinds_come_from_default() {
        let k = field_kinds::<T>();
        assert_eq!(
            k,
            vec![
                ("n".into(), FlagKind::Int),
                ("name".into(), FlagKind::Str),
                ("nested".into(), FlagKind::Other),
                ("on".into(), FlagKind::Bool),
                ("ratio".into(), FlagKind::Float),
            ]
        );
    }

    #[test]
    fn later_partial_wins_and_tables_replace() {
        let base = json!({"on": false, "n": 1, "nested": {"a": 1, "b": 2}});
        let a: Partial = [("on".into(), true.into()), ("n".into(), 2_i64.into())].into();
        let b: Partial = [
            ("n".into(), 3_i64.into()),
            ("nested".into(), FlagValue::from(json!({"a": 9}))),
        ]
        .into();
        let m = merge(base, &[a, b]);
        assert_eq!(m, json!({"on": true, "n": 3, "nested": {"a": 9}}));
    }

    #[test]
    fn changed_fields_lists_names_only() {
        let old = json!({"a": 1, "b": "x", "c": true});
        let new = json!({"a": 1, "b": "y", "d": 0});
        assert_eq!(changed_fields(&old, &new), vec!["b", "c", "d"]);
        assert_eq!(changed_fields(&old, &old), Vec::<String>::new());
    }

    #[test]
    fn values_round_trip_through_json() {
        let v = json!({"b": true, "i": -3, "f": 1.5, "s": "x", "l": [1, null], "t": {"k": 2}});
        assert_eq!(Value::from(FlagValue::from(v.clone())), v);
        assert_eq!(Value::from(FlagValue::Float(f64::NAN)), Value::Null);
    }
}
