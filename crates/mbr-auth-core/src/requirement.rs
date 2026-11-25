//! Role and group requirements a route can place on a caller, evaluated against
//! [`Memberships`].
//!
//! Evaluation is pure and fails closed: an empty `Any` or `All` denies. A [`Denial`] carries only
//! the kind of rule that failed, never role or group names, so it is safe to surface in a
//! response.

use std::fmt;

use crate::memberships::{GroupPath, Memberships, RoleScope};

/// A requirement on the caller's memberships.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Requirement {
    /// Hold role `name` in `scope`.
    Role {
        /// Role name.
        name: String,
        /// Where it must be held.
        scope: RoleScope,
    },
    /// Be in `path` (or, unless `exact`, one of its subgroups).
    Group {
        /// The group.
        path: GroupPath,
        /// Only the group itself satisfies the requirement.
        exact: bool,
    },
    /// At least one child holds.
    Any(Vec<Self>),
    /// Every child holds.
    All(Vec<Self>),
}

impl Requirement {
    /// A provider-wide (realm) role.
    #[must_use]
    pub fn role(name: impl Into<String>) -> Self {
        Self::Role {
            name: name.into(),
            scope: RoleScope::Provider,
        }
    }

    /// A role on a client (Keycloak client id) or other resource.
    #[must_use]
    pub fn client_role(client: impl Into<String>, name: impl Into<String>) -> Self {
        Self::Role {
            name: name.into(),
            scope: RoleScope::Resource(client.into()),
        }
    }

    /// Membership in `path` or one of its subgroups.
    #[must_use]
    pub const fn group(path: GroupPath) -> Self {
        Self::Group { path, exact: false }
    }

    /// Membership in exactly `path`.
    #[must_use]
    pub const fn group_exact(path: GroupPath) -> Self {
        Self::Group { path, exact: true }
    }

    /// Check `memberships`.
    ///
    /// # Errors
    /// A [`Denial`] naming the kind of rule that failed: for `Any`, the first child; for `All`,
    /// the first failing child. Empty `Any`/`All` deny as [`DenialKind::Role`].
    pub fn evaluate(&self, memberships: &Memberships) -> Result<(), Denial> {
        match self {
            Self::Role { name, scope } => {
                if memberships.has_role(name, scope) {
                    Ok(())
                } else {
                    Err(Denial::new(DenialKind::Role))
                }
            }
            Self::Group { path, exact } => {
                if memberships.in_group(path, *exact) {
                    Ok(())
                } else {
                    Err(Denial::new(DenialKind::Group))
                }
            }
            Self::Any(children) => {
                let mut first = None;
                for child in children {
                    match child.evaluate(memberships) {
                        Ok(()) => return Ok(()),
                        Err(d) => {
                            first.get_or_insert(d);
                        }
                    }
                }
                Err(first.unwrap_or_else(|| Denial::new(DenialKind::Role)))
            }
            Self::All(children) => {
                if children.is_empty() {
                    return Err(Denial::new(DenialKind::Role));
                }
                children.iter().try_for_each(|c| c.evaluate(memberships))
            }
        }
    }

    /// The rule kind, for metrics labels: `role`, `group`, `any` or `all`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Role { .. } => "role",
            Self::Group { .. } => "group",
            Self::Any(_) => "any",
            Self::All(_) => "all",
        }
    }
}

fn write_list(f: &mut fmt::Formatter<'_>, name: &str, items: &[Requirement]) -> fmt::Result {
    write!(f, "{name}(")?;
    for (i, r) in items.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{r}")?;
    }
    f.write_str(")")
}

impl fmt::Display for Requirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Role {
                name,
                scope: RoleScope::Provider,
            } => write!(f, "role(realm:{name})"),
            Self::Role {
                name,
                scope: RoleScope::Resource(r),
            } => write!(f, "role({r}:{name})"),
            Self::Group { path, exact: false } => write!(f, "group({path})"),
            Self::Group { path, exact: true } => write!(f, "group({path}, exact)"),
            Self::Any(c) => write_list(f, "any", c),
            Self::All(c) => write_list(f, "all", c),
        }
    }
}

/// Which kind of rule denied a caller.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenialKind {
    /// A role rule.
    Role,
    /// A group rule.
    Group,
}

impl DenialKind {
    /// The stable error code: `insufficient_role` or `insufficient_group`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Role => "insufficient_role",
            Self::Group => "insufficient_group",
        }
    }
}

/// A failed requirement. Carries no names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Denial {
    /// The kind of rule that failed.
    pub kind: DenialKind,
}

impl Denial {
    const fn new(kind: DenialKind) -> Self {
        Self { kind }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::memberships::ScopedRole;

    fn g(s: &str) -> GroupPath {
        GroupPath::parse(s).unwrap()
    }

    fn member() -> Memberships {
        let mut m = Memberships::default();
        m.roles.insert(ScopedRole::provider("admin"));
        m.roles.insert(ScopedRole::resource("keel", "deploy"));
        m.groups.insert(g("/ops/oncall"));
        m
    }

    fn deny(kind: DenialKind) -> Result<(), Denial> {
        Err(Denial { kind })
    }

    #[test]
    fn roles_respect_scope() {
        let m = member();
        assert_eq!(Requirement::role("admin").evaluate(&m), Ok(()));
        assert_eq!(
            Requirement::client_role("keel", "deploy").evaluate(&m),
            Ok(())
        );
        assert_eq!(
            Requirement::role("deploy").evaluate(&m),
            deny(DenialKind::Role)
        );
        assert_eq!(
            Requirement::client_role("other", "deploy").evaluate(&m),
            deny(DenialKind::Role)
        );
    }

    #[test]
    fn groups_inherit_unless_exact() {
        let m = member();
        assert_eq!(Requirement::group(g("/ops")).evaluate(&m), Ok(()));
        assert_eq!(
            Requirement::group_exact(g("/ops")).evaluate(&m),
            deny(DenialKind::Group)
        );
        assert_eq!(
            Requirement::group(g("/dev")).evaluate(&m),
            deny(DenialKind::Group)
        );
    }

    #[test]
    fn any_and_all_combine_and_fail_closed() {
        let m = member();
        let any = Requirement::Any(vec![
            Requirement::group(g("/dev")),
            Requirement::role("admin"),
        ]);
        assert_eq!(any.evaluate(&m), Ok(()));
        let any_fail = Requirement::Any(vec![
            Requirement::group(g("/dev")),
            Requirement::role("nope"),
        ]);
        assert_eq!(any_fail.evaluate(&m), deny(DenialKind::Group));
        let all = Requirement::All(vec![
            Requirement::role("admin"),
            Requirement::group(g("/dev")),
        ]);
        assert_eq!(all.evaluate(&m), deny(DenialKind::Group));
        assert_eq!(
            Requirement::Any(vec![]).evaluate(&m),
            deny(DenialKind::Role)
        );
        assert_eq!(
            Requirement::All(vec![]).evaluate(&m),
            deny(DenialKind::Role)
        );
        assert_eq!(
            Requirement::role("admin").evaluate(&Memberships::default()),
            deny(DenialKind::Role)
        );
    }

    #[test]
    fn display_is_the_audit_form() {
        let r = Requirement::All(vec![
            Requirement::role("admin"),
            Requirement::Any(vec![
                Requirement::client_role("keel", "deploy"),
                Requirement::group_exact(g("/ops")),
            ]),
        ]);
        assert_eq!(
            r.to_string(),
            "all(role(realm:admin), any(role(keel:deploy), group(/ops, exact)))"
        );
        assert_eq!(DenialKind::Group.code(), "insufficient_group");
    }
}
