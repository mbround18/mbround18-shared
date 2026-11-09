//! Reference ids shared by every capability (R3). Ids come from the caller, so the core needs
//! no clock or RNG: use `Uuid::now_v7()` at the edge.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Result, TenancyError};

macro_rules! id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
        pub struct $name(pub Uuid);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = TenancyError;
            fn from_str(s: &str) -> Result<Self> {
                Uuid::parse_str(s).map(Self).map_err(|e| TenancyError::Invalid {
                    field: stringify!($name),
                    reason: e.to_string(),
                })
            }
        }

        impl From<Uuid> for $name {
            fn from(u: Uuid) -> Self {
                Self(u)
            }
        }
    };
}

id!(
    /// The owning organisation of every record.
    TenantId
);
id!(
    /// A signed-in user acting within a tenant.
    MemberId
);
id!(
    /// A person (C2).
    PersonId
);
id!(
    /// An encounter (C3).
    EncounterId
);
id!(
    /// A gathering (C4).
    GatheringId
);
id!(
    /// A place (C4).
    PlaceId
);

fn check_kind(field: &'static str, kind: &str) -> Result<()> {
    let mut chars = kind.chars();
    let ok = kind.len() <= 32
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(TenancyError::Invalid {
            field,
            reason: format!("kind {kind:?} must match ^[a-z][a-z0-9_]{{0,31}}$"),
        })
    }
}

fn check_id(field: &'static str, id: &str) -> Result<()> {
    let n = id.chars().count();
    if n == 0 || n > 200 || id.trim() != id {
        return Err(TenancyError::Invalid {
            field,
            reason: "id must be 1 to 200 characters with no surrounding whitespace".into(),
        });
    }
    Ok(())
}

macro_rules! reference {
    ($(#[$m:meta])* $name:ident, $field:literal) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub struct $name {
            /// What kind of thing: `gathering`, `place`, `encounter`, `person` or a
            /// product-defined kind (`^[a-z][a-z0-9_]{0,31}$`).
            pub kind: String,
            /// Its id, 1 to 200 characters.
            pub id: String,
        }

        impl $name {
            /// A checked reference.
            ///
            /// # Errors
            /// [`TenancyError::Invalid`] when the kind or id breaks its rule.
            pub fn new(kind: impl Into<String>, id: impl Into<String>) -> Result<Self> {
                let (kind, id) = (kind.into(), id.into());
                check_kind($field, &kind)?;
                check_id($field, &id)?;
                Ok(Self { kind, id })
            }

            /// Re-check a value that arrived through serde.
            ///
            /// # Errors
            /// As [`Self::new`].
            pub fn validate(&self) -> Result<()> {
                check_kind($field, &self.kind)?;
                check_id($field, &self.id)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}:{}", self.kind, self.id)
            }
        }
    };
}

reference!(
    /// What an encounter is scoped to: a gathering, a place or a product-defined scope.
    ContextRef,
    "context"
);
reference!(
    /// What an annotation is attached to (FR-501).
    SubjectRef,
    "subject"
);

impl ContextRef {
    /// The context of a gathering.
    #[must_use]
    pub fn gathering(id: GatheringId) -> Self {
        Self {
            kind: "gathering".into(),
            id: id.to_string(),
        }
    }

    /// The context of a place.
    #[must_use]
    pub fn place(id: PlaceId) -> Self {
        Self {
            kind: "place".into(),
            id: id.to_string(),
        }
    }
}

impl SubjectRef {
    /// An encounter as a subject.
    #[must_use]
    pub fn encounter(id: EncounterId) -> Self {
        Self {
            kind: "encounter".into(),
            id: id.to_string(),
        }
    }

    /// A person as a subject.
    #[must_use]
    pub fn person(id: PersonId) -> Self {
        Self {
            kind: "person".into(),
            id: id.to_string(),
        }
    }
}
