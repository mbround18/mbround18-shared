//! Canonical SDL, drift assertions and the bless-or-assert test helper.
//!
//! The canonical form is the contract with the TypeScript side (`packages/contracts`): the
//! rules are in `specs/010-graphql-flags/contracts/schema-export.md`. In short, the parsed SDL
//! becomes a sorted list of "fact lines" (`Query.ping: String!`), with `extend` folded in and
//! descriptions and directives dropped. Two schemas that differ only in order, descriptions or
//! directives are equal; a renamed field, a changed type, argument or default is not.

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};

use async_graphql_parser::Positioned;
use async_graphql_parser::types::{
    FieldDefinition, InputValueDefinition, TypeDefinition, TypeKind, TypeSystemDefinition,
};
use async_graphql_value::ConstValue;
use mbr_config::{Lookup, ProcessEnv};
use sha2::{Digest as _, Sha256};

use crate::fs::{normalise, write_atomic};

/// Which side of a comparison an SDL came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The committed SDL (the file).
    Expected,
    /// The SDL the code produces now.
    Actual,
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Expected => "expected",
            Self::Actual => "actual",
        })
    }
}

/// Errors from the contract helpers.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ContractError {
    /// An SDL document does not parse.
    #[error("{which} SDL does not parse: {source}")]
    Parse {
        /// Which document failed.
        which: Side,
        /// The parser's error.
        #[source]
        source: async_graphql_parser::Error,
    },
    /// The canonical forms differ. `diff` lists removed (`-`) and added (`+`) fact lines.
    #[error("schema drift (- committed, + actual):\n{diff}")]
    Mismatch {
        /// One `-` or `+` fact line per change.
        diff: String,
    },
    /// The committed SDL could not be read.
    #[error("cannot read {}: {source}; {hint}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
        /// What to do about it.
        hint: String,
    },
    /// Writing the SDL (bless) or the cargo directives failed.
    #[error("cannot write {}: {source}", path.display())]
    Write {
        /// The file, or `-` for stdout.
        path: PathBuf,
        /// The I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The bless variable is set while `CI` is set; nothing was written.
    #[error("{var} is set but so is CI: bless locally and commit the SDL")]
    BlessInCi {
        /// The bless variable's name.
        var: String,
    },
}

/// An SDL document in canonical form: sorted, de-duplicated fact lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalSdl {
    lines: Vec<String>,
}

impl CanonicalSdl {
    /// Parse and canonicalise `sdl`. A syntax error is [`ContractError::Parse`] with
    /// [`Side::Actual`].
    ///
    /// # Errors
    /// [`ContractError::Parse`] when `sdl` is not a valid SDL document.
    pub fn parse(sdl: &str) -> Result<Self, ContractError> {
        Self::parse_as(sdl, Side::Actual)
    }

    pub(crate) fn parse_as(sdl: &str, which: Side) -> Result<Self, ContractError> {
        let doc = async_graphql_parser::parse_schema(sdl)
            .map_err(|source| ContractError::Parse { which, source })?;
        let mut lines = Vec::new();
        let mut schema_block = false;
        let mut type_names = BTreeSet::new();
        for def in &doc.definitions {
            match def {
                TypeSystemDefinition::Schema(s) => {
                    schema_block = true;
                    let s = &s.node;
                    for (op, name) in [
                        ("query", &s.query),
                        ("mutation", &s.mutation),
                        ("subscription", &s.subscription),
                    ] {
                        if let Some(name) = name {
                            lines.push(format!("schema.{op} = {}", name.node));
                        }
                    }
                }
                TypeSystemDefinition::Type(t) => {
                    type_names.insert(t.node.name.node.to_string());
                    type_lines(&t.node, &mut lines);
                }
                TypeSystemDefinition::Directive(_) => {}
            }
        }
        if !schema_block {
            for (op, name) in [
                ("query", "Query"),
                ("mutation", "Mutation"),
                ("subscription", "Subscription"),
            ] {
                if type_names.contains(name) {
                    lines.push(format!("schema.{op} = {name}"));
                }
            }
        }
        lines.sort_unstable();
        lines.dedup();
        Ok(Self { lines })
    }

    /// The fact lines, sorted.
    #[must_use]
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// The canonical text: fact lines joined with `\n`, with one trailing `\n`.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    /// Lowercase hex SHA-256 of [`text`](Self::text): the `CONTRACT_SDL_HASH`.
    #[must_use]
    pub fn hash_hex(&self) -> String {
        let digest = Sha256::digest(self.text().as_bytes());
        let mut hex = String::with_capacity(64);
        for byte in digest {
            let _ = write!(hex, "{byte:02x}");
        }
        hex
    }
}

fn type_lines(t: &TypeDefinition, out: &mut Vec<String>) {
    let name = t.name.node.as_str();
    match &t.kind {
        TypeKind::Scalar => out.push(format!("scalar {name}")),
        TypeKind::Object(o) => {
            out.push(format!("type {name}"));
            implements("type", name, &o.implements, out);
            fields(name, &o.fields, out);
        }
        TypeKind::Interface(i) => {
            out.push(format!("interface {name}"));
            implements("interface", name, &i.implements, out);
            fields(name, &i.fields, out);
        }
        TypeKind::Union(u) => {
            for member in &u.members {
                out.push(format!("union {name} = {}", member.node));
            }
        }
        TypeKind::Enum(e) => {
            out.push(format!("enum {name}"));
            for value in &e.values {
                out.push(format!("enum {name}.{}", value.node.value.node));
            }
        }
        TypeKind::InputObject(i) => {
            out.push(format!("input {name}"));
            for field in &i.fields {
                out.push(format!("{name}.{}", input_value(&field.node)));
            }
        }
    }
}

fn implements(
    kind: &str,
    name: &str,
    ifaces: &[Positioned<async_graphql_value::Name>],
    out: &mut Vec<String>,
) {
    for iface in ifaces {
        out.push(format!("{kind} {name} implements {}", iface.node));
    }
}

fn fields(owner: &str, fields: &[Positioned<FieldDefinition>], out: &mut Vec<String>) {
    for field in fields {
        let field = &field.node;
        let mut args: Vec<String> = field
            .arguments
            .iter()
            .map(|a| input_value(&a.node))
            .collect();
        args.sort_unstable();
        let args = if args.is_empty() {
            String::new()
        } else {
            format!("({})", args.join(", "))
        };
        out.push(format!(
            "{owner}.{}{args}: {}",
            field.name.node, field.ty.node
        ));
    }
}

/// `<name>: <Type>` or `<name>: <Type> = <default>`.
fn input_value(v: &InputValueDefinition) -> String {
    let mut s = format!("{}: {}", v.name.node, v.ty.node);
    if let Some(default) = &v.default_value {
        s.push_str(" = ");
        write_value(&default.node, &mut s);
    }
    s
}

/// GraphQL const-value literal with object keys sorted bytewise and `, ` separators.
fn write_value(v: &ConstValue, out: &mut String) {
    match v {
        ConstValue::Null => out.push_str("null"),
        ConstValue::Number(n) => {
            let _ = write!(out, "{n}");
        }
        ConstValue::String(s) => write_string(s, out),
        ConstValue::Boolean(b) => out.push_str(if *b { "true" } else { "false" }),
        ConstValue::Binary(bytes) => {
            out.push('[');
            for (i, b) in bytes.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                let _ = write!(out, "{b}");
            }
            out.push(']');
        }
        ConstValue::Enum(name) => out.push_str(name),
        ConstValue::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_value(item, out);
            }
            out.push(']');
        }
        ConstValue::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_unstable_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            out.push('{');
            for (i, (key, value)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(key);
                out.push_str(": ");
                write_value(value, out);
            }
            out.push('}');
        }
    }
}

/// Double-quoted with graphql-js `print` escaping: `\"`, `\\`, `\b`, `\f`, `\n`, `\r`, `\t`,
/// and `\uXXXX` (upper-case hex) for other C0 controls and U+007F..=U+009F.
fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (0x7f..=0x9f).contains(&(c as u32)) => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `Ok` when `expected` and `actual` have the same canonical form, else
/// [`ContractError::Mismatch`] listing the differing fact lines.
///
/// # Errors
/// [`ContractError::Parse`] when either side does not parse; [`ContractError::Mismatch`] on
/// drift.
pub fn assert_sdl_matches(expected: &str, actual: &str) -> Result<(), ContractError> {
    let expected = CanonicalSdl::parse_as(expected, Side::Expected)?.text();
    let actual = CanonicalSdl::parse_as(actual, Side::Actual)?.text();
    if expected == actual {
        return Ok(());
    }
    let mut diff = String::new();
    for change in similar::TextDiff::from_lines(&expected, &actual).iter_all_changes() {
        let sign = match change.tag() {
            similar::ChangeTag::Delete => '-',
            similar::ChangeTag::Insert => '+',
            similar::ChangeTag::Equal => continue,
        };
        diff.push(sign);
        diff.push_str(change.value());
    }
    Err(ContractError::Mismatch { diff })
}

/// Bless or assert the committed SDL at `path` against `actual_sdl`, reading `env_var` and
/// `CI` from the process environment. See [`bless_or_assert_with`].
///
/// # Errors
/// As [`bless_or_assert_with`].
pub fn bless_or_assert(
    path: impl AsRef<Path>,
    actual_sdl: &str,
    env_var: &str,
) -> Result<(), ContractError> {
    bless_or_assert_with(path, actual_sdl, env_var, &ProcessEnv)
}

/// With `env_var` set to `1` or `true` (any case): write `actual_sdl` to `path` (LF, one
/// trailing newline, atomic), unless `CI` is non-empty. Otherwise read `path` and
/// [`assert_sdl_matches`] against it.
///
/// # Errors
/// [`ContractError::BlessInCi`] when blessing under CI; [`ContractError::Write`] when the write
/// fails; [`ContractError::Read`] when the committed file is missing (the hint names
/// `env_var`); [`ContractError::Parse`] or [`ContractError::Mismatch`] from the comparison.
pub fn bless_or_assert_with<L: Lookup + ?Sized>(
    path: impl AsRef<Path>,
    actual_sdl: &str,
    env_var: &str,
    env: &L,
) -> Result<(), ContractError> {
    let path = path.as_ref();
    let bless = env
        .get(env_var)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    if bless {
        if env.get("CI").is_some_and(|v| !v.is_empty()) {
            return Err(ContractError::BlessInCi {
                var: env_var.to_owned(),
            });
        }
        return write_atomic(path, &normalise(actual_sdl)).map_err(|source| ContractError::Write {
            path: path.to_path_buf(),
            source,
        });
    }
    let expected = std::fs::read_to_string(path).map_err(|source| ContractError::Read {
        path: path.to_path_buf(),
        source,
        hint: format!("run the test with `{env_var}=1` to write it"),
    })?;
    assert_sdl_matches(&expected, actual_sdl)
}
