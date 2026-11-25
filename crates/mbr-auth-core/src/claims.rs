//! Mapping raw provider claims onto an [`Identity`].

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::AuthError;
use crate::identity::{Identity, Role};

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
}

impl ClaimsConfig {
    fn with_claim(claim: impl Into<String>) -> Self {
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
        }
    }

    /// Roles in a top-level `roles` claim.
    #[must_use]
    pub fn generic() -> Self {
        Self::with_claim("roles")
    }

    /// Keycloak realm roles: `realm_access.roles`.
    #[must_use]
    pub fn keycloak() -> Self {
        Self::with_claim("realm_access.roles")
    }

    /// Keycloak client roles: `resource_access["<client_id>"].roles`.
    #[must_use]
    pub fn keycloak_client(client_id: &str) -> Self {
        Self::with_claim(format!("resource_access[\"{client_id}\"].roles"))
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
        memberships: crate::memberships::Memberships::default(),
    })
}
