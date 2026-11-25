//! Provider-agnostic roles and groups: what an identity is a member of, beyond the three coarse
//! [`crate::Role`]s.
//!
//! Keycloak realm roles, client roles and groups, GitHub orgs and teams, and Discord guilds and
//! guild roles all land here. See `specs/016-auth-provider-macros/data-model.md`.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Default cap on roles and on groups per identity.
pub const DEFAULT_MEMBERSHIP_CAP: usize = 256;

/// Where a role applies.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleScope {
    /// Provider-wide: a Keycloak realm role, or a plain `roles` claim entry.
    Provider,
    /// Scoped to a resource: a Keycloak client id or a Discord guild id.
    Resource(String),
}

impl RoleScope {
    /// A resource scope.
    #[must_use]
    pub fn resource(id: impl Into<String>) -> Self {
        Self::Resource(id.into())
    }
}

impl fmt::Display for RoleScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Provider => f.write_str("realm"),
            Self::Resource(r) => write!(f, "client={r}"),
        }
    }
}

/// A role name plus where it applies.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ScopedRole {
    /// The role name, case preserved.
    pub name: String,
    /// Where it applies.
    pub scope: RoleScope,
}

impl ScopedRole {
    /// A provider-wide (realm) role.
    #[must_use]
    pub fn provider(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            scope: RoleScope::Provider,
        }
    }

    /// A role scoped to `resource` (a client id or guild id).
    #[must_use]
    pub fn resource(resource: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            scope: RoleScope::Resource(resource.into()),
        }
    }
}

impl fmt::Display for ScopedRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.scope {
            RoleScope::Provider => write!(f, "realm:{}", self.name),
            RoleScope::Resource(r) => write!(f, "{r}:{}", self.name),
        }
    }
}

/// A group path that is not valid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("group path must have at least one non-blank segment, e.g. `/ops`")]
pub struct InvalidGroupPath;

/// A normalized group path: a leading `/`, no trailing `/`, no repeated `/`, no blank segment,
/// case preserved. `ops`, `/ops/` and `//ops` all normalize to `/ops`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct GroupPath(String);

impl GroupPath {
    /// Parse and normalize.
    ///
    /// # Errors
    /// [`InvalidGroupPath`] when no segment remains or a segment is only whitespace.
    pub fn parse(raw: &str) -> Result<Self, InvalidGroupPath> {
        let mut out = String::with_capacity(raw.len() + 1);
        for seg in raw.split('/').filter(|s| !s.is_empty()) {
            if seg.trim().is_empty() {
                return Err(InvalidGroupPath);
            }
            out.push('/');
            out.push_str(seg);
        }
        if out.is_empty() {
            return Err(InvalidGroupPath);
        }
        Ok(Self(out))
    }

    /// The normalized text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// True when `self` is `parent` or one of its subgroups.
    #[must_use]
    pub fn is_within(&self, parent: &Self) -> bool {
        self.0 == parent.0
            || (self.0.len() > parent.0.len()
                && self.0.starts_with(&parent.0)
                && self.0.as_bytes()[parent.0.len()] == b'/')
    }
}

impl FromStr for GroupPath {
    type Err = InvalidGroupPath;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<String> for GroupPath {
    type Error = InvalidGroupPath;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(&s)
    }
}

impl From<GroupPath> for String {
    fn from(g: GroupPath) -> Self {
        g.0
    }
}

impl fmt::Display for GroupPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for GroupPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GroupPath({})", self.0)
    }
}

/// Roles and groups an identity holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memberships {
    /// Scoped roles.
    #[serde(default)]
    pub roles: BTreeSet<ScopedRole>,
    /// Groups.
    #[serde(default)]
    pub groups: BTreeSet<GroupPath>,
}

impl Memberships {
    /// No roles and no groups.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.roles.is_empty() && self.groups.is_empty()
    }

    /// Add every role and group of `other`.
    pub fn merge(&mut self, other: &Self) {
        self.roles.extend(other.roles.iter().cloned());
        self.groups.extend(other.groups.iter().cloned());
    }

    /// `self` plus `other`.
    #[must_use]
    pub fn merged(mut self, other: &Self) -> Self {
        self.merge(other);
        self
    }

    /// Whether the role `name` is held in `scope`.
    #[must_use]
    pub fn has_role(&self, name: &str, scope: &RoleScope) -> bool {
        self.roles
            .iter()
            .any(|r| r.name == name && &r.scope == scope)
    }

    /// Whether the identity is in `group` (or, unless `exact`, one of its subgroups).
    #[must_use]
    pub fn in_group(&self, group: &GroupPath, exact: bool) -> bool {
        if exact {
            self.groups.contains(group)
        } else {
            self.groups.iter().any(|g| g.is_within(group))
        }
    }

    /// Keep at most `max_roles` roles and `max_groups` groups, dropping the last entries in
    /// sorted order. Returns true when anything was dropped.
    pub fn cap(&mut self, max_roles: usize, max_groups: usize) -> bool {
        let roles = truncate(&mut self.roles, max_roles);
        let groups = truncate(&mut self.groups, max_groups);
        roles || groups
    }
}

fn truncate<T: Ord + Clone>(set: &mut BTreeSet<T>, max: usize) -> bool {
    let Some(first_dropped) = set.iter().nth(max).cloned() else {
        return false;
    };
    set.split_off(&first_dropped);
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn g(s: &str) -> GroupPath {
        GroupPath::parse(s).unwrap()
    }

    #[test]
    fn group_paths_normalize() {
        assert_eq!(g("ops").as_str(), "/ops");
        assert_eq!(g("/ops/").as_str(), "/ops");
        assert_eq!(g("//ops///oncall").as_str(), "/ops/oncall");
        assert_eq!(g("/Ops/OnCall").as_str(), "/Ops/OnCall");
        assert_eq!(GroupPath::parse(""), Err(InvalidGroupPath));
        assert_eq!(GroupPath::parse("///"), Err(InvalidGroupPath));
        assert_eq!(GroupPath::parse("/ops/ /x"), Err(InvalidGroupPath));
    }

    #[test]
    fn subgroups_are_within_parents_only_on_segment_boundaries() {
        assert!(g("/ops").is_within(&g("/ops")));
        assert!(g("/ops/oncall").is_within(&g("/ops")));
        assert!(g("/ops/oncall/eu").is_within(&g("/ops")));
        assert!(!g("/opsx").is_within(&g("/ops")));
        assert!(!g("/ops").is_within(&g("/ops/oncall")));
        assert!(!g("/OPS/oncall").is_within(&g("/ops")));
    }

    #[test]
    fn group_path_serde_normalizes_and_rejects() {
        let p: GroupPath = serde_json::from_str("\"ops/oncall/\"").unwrap();
        assert_eq!(p.as_str(), "/ops/oncall");
        assert_eq!(serde_json::to_string(&p).unwrap(), "\"/ops/oncall\"");
        assert!(serde_json::from_str::<GroupPath>("\"//\"").is_err());
    }

    #[test]
    fn scoped_role_serde_forms() {
        assert_eq!(
            serde_json::to_value(ScopedRole::provider("admin")).unwrap(),
            serde_json::json!({"name": "admin", "scope": "provider"})
        );
        assert_eq!(
            serde_json::to_value(ScopedRole::resource("keel", "deploy")).unwrap(),
            serde_json::json!({"name": "deploy", "scope": {"resource": "keel"}})
        );
        assert_eq!(
            ScopedRole::resource("keel", "deploy").to_string(),
            "keel:deploy"
        );
        assert_eq!(ScopedRole::provider("admin").to_string(), "realm:admin");
    }

    #[test]
    fn membership_queries() {
        let mut m = Memberships::default();
        assert!(m.is_empty());
        m.roles.insert(ScopedRole::provider("admin"));
        m.roles.insert(ScopedRole::resource("keel", "deploy"));
        m.groups.insert(g("/ops/oncall"));
        assert!(m.has_role("admin", &RoleScope::Provider));
        assert!(!m.has_role("admin", &RoleScope::resource("keel")));
        assert!(m.has_role("deploy", &RoleScope::resource("keel")));
        assert!(m.in_group(&g("/ops"), false));
        assert!(!m.in_group(&g("/ops"), true));
        assert!(m.in_group(&g("/ops/oncall"), true));

        let mut other = Memberships::default();
        other.groups.insert(g("/ops/oncall"));
        other.groups.insert(g("/dev"));
        m.merge(&other);
        assert_eq!(m.groups.len(), 2);
    }

    #[test]
    fn cap_keeps_the_first_entries_in_sorted_order() {
        let mut m = Memberships::default();
        for i in 0..5 {
            m.roles.insert(ScopedRole::provider(format!("r{i}")));
            m.groups.insert(g(&format!("/g{i}")));
        }
        assert!(!m.clone().cap(5, 5));
        assert!(m.cap(3, 2));
        let roles: Vec<_> = m.roles.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(roles, ["r0", "r1", "r2"]);
        let groups: Vec<_> = m.groups.iter().map(GroupPath::as_str).collect();
        assert_eq!(groups, ["/g0", "/g1"]);
    }

    #[test]
    fn empty_memberships_round_trip_from_missing_fields() {
        let m: Memberships = serde_json::from_str("{}").unwrap();
        assert!(m.is_empty());
    }
}
