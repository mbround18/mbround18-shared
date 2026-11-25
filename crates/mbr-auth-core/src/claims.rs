//! Mapping raw provider claims onto an [`Identity`].

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::AuthError;
use crate::identity::{Identity, Role};
use crate::memberships::{DEFAULT_MEMBERSHIP_CAP, GroupPath, Memberships, ScopedRole};

/// Raw claims as a JSON object.
pub type Claims = serde_json::Map<String, serde_json::Value>;

/// Which claim carries roles and which values mean what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleMapping {
    /// Dotted path, e.g. `realm_access.roles` or `resource_access["keel"].roles`.
    pub claim: String,
    /// Values granting [`Role::Owner`].
    #[serde(default)]
    pub owner: Vec<String>,
    /// Values granting [`Role::Admin`].
    #[serde(default)]
    pub admin: Vec<String>,
    /// Values granting [`Role::User`]; empty means everyone who passes `required` is a user.
    #[serde(default)]
    pub user: Vec<String>,
    /// Any-of gate; empty means no gate.
    #[serde(default)]
    pub required: Vec<String>,
}

impl RoleMapping {
    /// fathom keel's `required: true`: only values named in `owner`, `admin` or `user` may sign
    /// in; everyone else is [`AuthError::NotAMember`].
    #[must_use]
    pub fn require_mapped(mut self) -> Self {
        self.required = self
            .owner
            .iter()
            .chain(&self.admin)
            .chain(&self.user)
            .cloned()
            .collect();
        self
    }
}

/// Where to find the standard fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimsConfig {
    /// Default `sub`.
    pub subject: String,
    /// Default `email`.
    pub email: String,
    /// Default `name`, falling back to `preferred_username`.
    pub name: String,
    /// Role mapping.
    pub roles: RoleMapping,
    /// Where roles and groups live, for [`Identity::memberships`].
    #[serde(default)]
    pub memberships: MembershipMapping,
}

/// Which claims carry roles and groups, mapped onto [`Memberships`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MembershipMapping {
    /// Claim paths holding arrays of provider-wide role names.
    #[serde(default)]
    pub realm_roles: Vec<String>,
    /// Claim path of an object `{<client>: {roles: [..]}}`; each entry gives roles scoped to
    /// that client.
    #[serde(default)]
    pub client_roles: Option<String>,
    /// Clients whose roles are kept; empty keeps every client.
    #[serde(default)]
    pub client_filter: Vec<String>,
    /// Claim paths holding arrays of group paths.
    #[serde(default)]
    pub groups: Vec<String>,
    /// Cap on roles.
    #[serde(default = "default_cap")]
    pub max_roles: usize,
    /// Cap on groups.
    #[serde(default = "default_cap")]
    pub max_groups: usize,
}

const fn default_cap() -> usize {
    DEFAULT_MEMBERSHIP_CAP
}

impl MembershipMapping {
    /// Map nothing.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            realm_roles: Vec::new(),
            client_roles: None,
            client_filter: Vec::new(),
            groups: Vec::new(),
            max_roles: DEFAULT_MEMBERSHIP_CAP,
            max_groups: DEFAULT_MEMBERSHIP_CAP,
        }
    }

    /// A top-level `roles` array and a top-level `groups` array.
    #[must_use]
    pub fn generic() -> Self {
        Self {
            realm_roles: vec!["roles".into()],
            groups: vec!["groups".into()],
            ..Self::none()
        }
    }

    /// Keycloak: `realm_access.roles`, `resource_access.<client>.roles` and `groups`.
    #[must_use]
    pub fn keycloak() -> Self {
        Self {
            realm_roles: vec!["realm_access.roles".into()],
            client_roles: Some("resource_access".into()),
            groups: vec!["groups".into()],
            ..Self::none()
        }
    }

    /// Keep only the roles of these clients.
    #[must_use]
    pub fn only_clients<I, S>(mut self, clients: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.client_filter = clients.into_iter().map(Into::into).collect();
        self
    }

    /// Read [`Memberships`] out of `claims`. Invalid group paths are skipped; the sets are capped,
    /// with one `warn!` when anything is dropped.
    #[must_use]
    pub fn map(&self, claims: &Claims) -> Memberships {
        let mut m = Memberships::default();
        for path in &self.realm_roles {
            m.roles
                .extend(string_array(lookup(claims, path)).map(ScopedRole::provider));
        }
        if let Some(serde_json::Value::Object(clients)) =
            self.client_roles.as_deref().and_then(|p| lookup(claims, p))
        {
            for (client, entry) in clients {
                if !self.client_filter.is_empty() && !self.client_filter.contains(client) {
                    continue;
                }
                m.roles.extend(
                    string_array(entry.get("roles"))
                        .map(|role| ScopedRole::resource(client.clone(), role)),
                );
            }
        }
        for path in &self.groups {
            for raw in string_array(lookup(claims, path)) {
                if let Ok(g) = GroupPath::parse(&raw) {
                    m.groups.insert(g);
                } else {
                    tracing::debug!("skipping an invalid group path claim entry");
                }
            }
        }
        if m.cap(self.max_roles, self.max_groups) {
            tracing::warn!(
                max_roles = self.max_roles,
                max_groups = self.max_groups,
                "memberships exceeded the cap; extra entries were dropped"
            );
        }
        m
    }
}

impl Default for MembershipMapping {
    fn default() -> Self {
        Self::none()
    }
}

fn string_array(v: Option<&serde_json::Value>) -> impl Iterator<Item = String> + '_ {
    v.and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_owned))
}

impl ClaimsConfig {
    fn with_claim(claim: impl Into<String>, memberships: MembershipMapping) -> Self {
        Self {
            subject: "sub".into(),
            email: "email".into(),
            name: "name".into(),
            roles: RoleMapping {
                claim: claim.into(),
                owner: vec!["owner".into()],
                admin: vec!["admin".into()],
                user: Vec::new(),
                required: Vec::new(),
            },
            memberships,
        }
    }

    /// Roles in a top-level `roles` claim.
    #[must_use]
    pub fn generic() -> Self {
        Self::with_claim("roles", MembershipMapping::generic())
    }

    /// Keycloak realm roles: `realm_access.roles`.
    #[must_use]
    pub fn keycloak() -> Self {
        Self::with_claim("realm_access.roles", MembershipMapping::keycloak())
    }

    /// Keycloak client roles: `resource_access["<client_id>"].roles`.
    #[must_use]
    pub fn keycloak_client(client_id: &str) -> Self {
        Self::with_claim(
            format!("resource_access[\"{client_id}\"].roles"),
            MembershipMapping::keycloak(),
        )
    }
}

impl Default for ClaimsConfig {
    fn default() -> Self {
        Self::generic()
    }
}

/// Split a path into segments: `a.b["c.d"].e` → `["a", "b", "c.d", "e"]`.
fn segments(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = path.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '.' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            '[' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                let quoted = chars.peek() == Some(&'"');
                if quoted {
                    chars.next();
                }
                let mut key = String::new();
                for k in chars.by_ref() {
                    if (quoted && k == '"') || (!quoted && k == ']') {
                        break;
                    }
                    key.push(k);
                }
                if quoted {
                    // consume the closing ']'
                    for k in chars.by_ref() {
                        if k == ']' {
                            break;
                        }
                    }
                }
                out.push(key);
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Look up a dotted / bracketed path in `claims`.
#[must_use]
pub fn lookup<'a>(claims: &'a Claims, path: &str) -> Option<&'a serde_json::Value> {
    let mut segs = segments(path).into_iter();
    let mut cur = claims.get(&segs.next()?)?;
    for seg in segs {
        cur = match cur {
            serde_json::Value::Object(m) => m.get(&seg)?,
            serde_json::Value::Array(a) => a.get(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn as_string_set(v: Option<&serde_json::Value>) -> BTreeSet<String> {
    match v {
        Some(serde_json::Value::String(s)) => s
            .split([' ', ','])
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect(),
        Some(serde_json::Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect(),
        _ => BTreeSet::new(),
    }
}

fn string_claim<'a>(claims: &'a Claims, path: &str) -> Option<&'a str> {
    lookup(claims, path).and_then(serde_json::Value::as_str)
}

/// Map `claims` onto an [`Identity`] for `issuer`.
///
/// # Errors
/// [`AuthError::InvalidToken`] when the subject claim is missing; [`AuthError::NotAMember`] when
/// `required` is non-empty and none of its values is present.
pub fn map_identity(
    claims: &Claims,
    issuer: &str,
    cfg: &ClaimsConfig,
) -> Result<Identity, AuthError> {
    let subject = string_claim(claims, &cfg.subject)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AuthError::InvalidToken(format!("missing `{}` claim", cfg.subject)))?
        .to_owned();
    let granted = as_string_set(lookup(claims, &cfg.roles.claim));
    let any = |wanted: &[String]| wanted.iter().any(|w| granted.contains(w));
    if !cfg.roles.required.is_empty() && !any(&cfg.roles.required) {
        return Err(AuthError::NotAMember);
    }
    let mut roles = BTreeSet::new();
    if any(&cfg.roles.owner) {
        roles.insert(Role::Owner);
    }
    if any(&cfg.roles.admin) {
        roles.insert(Role::Admin);
    }
    if cfg.roles.user.is_empty() || any(&cfg.roles.user) {
        roles.insert(Role::User);
    }
    let display_name = string_claim(claims, &cfg.name)
        .or_else(|| string_claim(claims, "preferred_username"))
        .map(str::to_owned);
    Ok(Identity {
        subject,
        issuer: issuer.to_owned(),
        email: string_claim(claims, &cfg.email).map(str::to_owned),
        display_name,
        roles,
        claims: claims.clone(),
        memberships: cfg.memberships.map(claims),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod membership_tests {
    use super::*;
    use crate::memberships::RoleScope;

    fn keycloak_claims() -> Claims {
        serde_json::json!({
            "sub": "alice",
            "realm_access": {"roles": ["admin", "offline_access"]},
            "resource_access": {
                "keel": {"roles": ["deploy"]},
                "account": {"roles": ["manage-account"]}
            },
            "groups": ["/ops/oncall", "dev", "//", "/ /x"]
        })
        .as_object()
        .unwrap()
        .clone()
    }

    #[test]
    fn keycloak_realm_client_and_groups_map() {
        let id = map_identity(&keycloak_claims(), "https://kc", &ClaimsConfig::keycloak()).unwrap();
        let m = &id.memberships;
        assert!(m.has_role("admin", &RoleScope::Provider));
        assert!(m.has_role("offline_access", &RoleScope::Provider));
        assert!(m.has_role("deploy", &RoleScope::resource("keel")));
        assert!(m.has_role("manage-account", &RoleScope::resource("account")));
        let groups: Vec<_> = m.groups.iter().map(GroupPath::as_str).collect();
        assert_eq!(groups, ["/dev", "/ops/oncall"], "invalid entries skipped");
        // SC-005: the coarse roles are what they were before memberships existed.
        assert_eq!(id.roles, BTreeSet::from([Role::Admin, Role::User]));
    }

    #[test]
    fn client_filter_keeps_only_named_clients() {
        let mut cfg = ClaimsConfig::keycloak();
        cfg.memberships = MembershipMapping::keycloak().only_clients(["keel"]);
        let m = map_identity(&keycloak_claims(), "i", &cfg)
            .unwrap()
            .memberships;
        assert!(m.has_role("deploy", &RoleScope::resource("keel")));
        assert!(!m.has_role("manage-account", &RoleScope::resource("account")));
    }

    #[test]
    fn caps_apply() {
        let mut cfg = ClaimsConfig::keycloak();
        cfg.memberships.max_roles = 2;
        cfg.memberships.max_groups = 1;
        let m = map_identity(&keycloak_claims(), "i", &cfg)
            .unwrap()
            .memberships;
        assert_eq!(m.roles.len(), 2);
        assert_eq!(m.groups.len(), 1);
    }

    #[test]
    fn none_and_generic_presets() {
        let mut cfg = ClaimsConfig::generic();
        cfg.memberships = MembershipMapping::none();
        assert!(
            map_identity(&keycloak_claims(), "i", &cfg)
                .unwrap()
                .memberships
                .is_empty()
        );
        let claims = serde_json::json!({"sub": "a", "roles": ["r"], "groups": ["g"]})
            .as_object()
            .unwrap()
            .clone();
        let m = map_identity(&claims, "i", &ClaimsConfig::generic())
            .unwrap()
            .memberships;
        assert!(m.has_role("r", &RoleScope::Provider));
        assert!(m.in_group(&GroupPath::parse("/g").unwrap(), true));
    }

    #[test]
    fn old_configs_deserialize_without_memberships() {
        let cfg: ClaimsConfig = serde_json::from_value(serde_json::json!({
            "subject": "sub", "email": "email", "name": "name",
            "roles": {"claim": "roles"}
        }))
        .unwrap();
        assert_eq!(cfg.memberships, MembershipMapping::none());
    }
}
