//! Scopes: [`ScopeSet`], the declared [`ScopeCatalog`] and inclusion (research R16).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{AuthzError, Result};

/// A set of scope IDs. Displayed and parsed as the OAuth space-separated list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ScopeSet(BTreeSet<String>);

impl ScopeSet {
    /// An empty set.
    #[must_use]
    pub const fn new() -> Self {
        Self(BTreeSet::new())
    }

    /// Parse a space-separated list; empty items are skipped. Each ID must be valid.
    ///
    /// # Errors
    /// [`AuthzError::InvalidScope`] for a malformed ID.
    pub fn parse(text: &str) -> Result<Self> {
        let mut set = BTreeSet::new();
        for id in text.split(' ').filter(|s| !s.is_empty()) {
            if !valid_id(id) {
                return Err(AuthzError::InvalidScope("malformed scope"));
            }
            set.insert(id.to_owned());
        }
        Ok(Self(set))
    }

    /// Whether the set holds `id` (no inclusion).
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.0.contains(id)
    }

    /// Whether every scope in `other` is in this set (no inclusion).
    #[must_use]
    pub fn is_superset(&self, other: &Self) -> bool {
        self.0.is_superset(&other.0)
    }

    /// The IDs, sorted.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    /// How many scopes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the set is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The union of two sets.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        Self(self.0.union(&other.0).cloned().collect())
    }

    /// Scopes in this set and not in `other`.
    #[must_use]
    pub fn difference(&self, other: &Self) -> Self {
        Self(self.0.difference(&other.0).cloned().collect())
    }

    /// The intersection.
    #[must_use]
    pub fn intersection(&self, other: &Self) -> Self {
        Self(self.0.intersection(&other.0).cloned().collect())
    }
}

impl<S: Into<String>> FromIterator<S> for ScopeSet {
    fn from_iter<I: IntoIterator<Item = S>>(iter: I) -> Self {
        Self(iter.into_iter().map(Into::into).collect())
    }
}

impl fmt::Display for ScopeSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for id in &self.0 {
            if !first {
                f.write_str(" ")?;
            }
            f.write_str(id)?;
            first = false;
        }
        Ok(())
    }
}

/// `1–64` characters of `[a-z0-9:._-]`.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b":._-".contains(&b))
}

/// One declared scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Scope {
    /// The ID, `1–64` characters of `[a-z0-9:._-]`.
    pub id: String,
    /// Plain words for the consent page, `1–200` characters.
    pub description: String,
    /// Used when a request names no scope.
    pub default: bool,
    /// Other declared scopes this one grants.
    pub includes: BTreeSet<String>,
}

/// Every declared scope and, for each, everything it grants.
#[derive(Debug, Clone, Default)]
pub struct ScopeCatalog {
    scopes: BTreeMap<String, Scope>,
    closure: BTreeMap<String, BTreeSet<String>>,
}

impl ScopeCatalog {
    /// Build from declarations: checks IDs, text, duplicates, inclusion targets and loops,
    /// then computes each scope's closure.
    ///
    /// # Errors
    /// [`AuthzError::Config`] naming the problem.
    pub fn new(scopes: impl IntoIterator<Item = Scope>) -> Result<Self> {
        let mut map = BTreeMap::new();
        for scope in scopes {
            if !valid_id(&scope.id) {
                return Err(AuthzError::Config(format!(
                    "scope id {:?} must be 1–64 characters of [a-z0-9:._-]",
                    scope.id
                )));
            }
            let len = scope.description.chars().count();
            if !(1..=200).contains(&len) {
                return Err(AuthzError::Config(format!(
                    "scope {} needs a description of 1–200 characters",
                    scope.id
                )));
            }
            if map.contains_key(&scope.id) {
                return Err(AuthzError::Config(format!(
                    "scope {} is declared twice",
                    scope.id
                )));
            }
            map.insert(scope.id.clone(), scope);
        }
        for scope in map.values() {
            for inc in &scope.includes {
                if !map.contains_key(inc) {
                    return Err(AuthzError::Config(format!(
                        "scope {} includes {inc}, which is not declared",
                        scope.id
                    )));
                }
            }
        }
        let mut closure = BTreeMap::new();
        for id in map.keys() {
            let mut seen = BTreeSet::new();
            let mut path = vec![id.clone()];
            walk(&map, id, &mut seen, &mut path)?;
            seen.insert(id.clone());
            closure.insert(id.clone(), seen);
        }
        Ok(Self {
            scopes: map,
            closure,
        })
    }

    /// The declared scope with this ID.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Scope> {
        self.scopes.get(id)
    }

    /// Whether `id` is declared.
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.scopes.contains_key(id)
    }

    /// Every declared scope, sorted by ID.
    pub fn iter(&self) -> impl Iterator<Item = &Scope> {
        self.scopes.values()
    }

    /// The scopes used when a request names none.
    #[must_use]
    pub fn defaults(&self) -> ScopeSet {
        self.scopes
            .values()
            .filter(|s| s.default)
            .map(|s| s.id.clone())
            .collect()
    }

    /// Everything `held` grants, inclusion applied.
    #[must_use]
    pub fn effective(&self, held: &ScopeSet) -> ScopeSet {
        held.iter()
            .flat_map(|id| {
                self.closure
                    .get(id)
                    .map_or_else(|| vec![id.to_owned()], |c| c.iter().cloned().collect())
            })
            .collect()
    }

    /// The scopes in `needed` that `held` does not grant, inclusion applied.
    #[must_use]
    pub fn missing(&self, held: &ScopeSet, needed: &ScopeSet) -> ScopeSet {
        needed.difference(&self.effective(held))
    }

    /// Whether `held` grants every scope in `needed`.
    #[must_use]
    pub fn allows(&self, held: &ScopeSet, needed: &ScopeSet) -> bool {
        self.missing(held, needed).is_empty()
    }

    /// Check that every ID in `set` is declared.
    ///
    /// # Errors
    /// [`AuthzError::InvalidScope`].
    pub fn check_declared(&self, set: &ScopeSet) -> Result<()> {
        if set.iter().all(|id| self.contains(id)) {
            Ok(())
        } else {
            Err(AuthzError::InvalidScope("unknown scope"))
        }
    }
}

fn walk(
    map: &BTreeMap<String, Scope>,
    id: &str,
    seen: &mut BTreeSet<String>,
    path: &mut Vec<String>,
) -> Result<()> {
    let Some(scope) = map.get(id) else {
        return Ok(());
    };
    for inc in &scope.includes {
        if path.contains(inc) {
            path.push(inc.clone());
            return Err(AuthzError::Config(format!(
                "scope inclusion loops: {}",
                path.join(" → ")
            )));
        }
        if seen.insert(inc.clone()) {
            path.push(inc.clone());
            walk(map, inc, seen, path)?;
            path.pop();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn scope(id: &str, includes: &[&str]) -> Scope {
        Scope {
            id: id.to_owned(),
            description: format!("{id} things"),
            default: id.ends_with(":read"),
            includes: includes.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn catalog() -> ScopeCatalog {
        ScopeCatalog::new([
            scope("lore:read", &[]),
            scope("lore:write", &["lore:read"]),
            scope("admin", &["lore:write"]),
        ])
        .unwrap()
    }

    #[test]
    fn parse_and_display() {
        let set = ScopeSet::parse("lore:write  lore:read").unwrap();
        assert_eq!(set.to_string(), "lore:read lore:write");
        assert!(ScopeSet::parse("Bad").is_err());
        assert!(ScopeSet::parse("").unwrap().is_empty());
    }

    #[test]
    fn inclusion_is_transitive() {
        let c = catalog();
        let admin: ScopeSet = std::iter::once("admin").collect();
        assert_eq!(
            c.effective(&admin).to_string(),
            "admin lore:read lore:write"
        );
        let read: ScopeSet = std::iter::once("lore:read").collect();
        let write: ScopeSet = std::iter::once("lore:write").collect();
        assert!(c.allows(&write, &read));
        assert!(!c.allows(&read, &write));
        assert_eq!(c.missing(&read, &write).to_string(), "lore:write");
        assert_eq!(c.defaults().to_string(), "lore:read");
    }

    #[test]
    fn bad_declarations_are_refused() {
        let looped = ScopeCatalog::new([scope("a", &["b"]), scope("b", &["a"])]);
        let msg = looped.unwrap_err().to_string();
        assert!(msg.contains("loops"), "{msg}");
        assert!(ScopeCatalog::new([scope("a", &["missing"])]).is_err());
        assert!(ScopeCatalog::new([scope("a", &[]), scope("a", &[])]).is_err());
        assert!(ScopeCatalog::new([scope("Bad", &[])]).is_err());
        let mut long = scope("a", &[]);
        long.description = "x".repeat(201);
        assert!(ScopeCatalog::new([long]).is_err());
    }
}
