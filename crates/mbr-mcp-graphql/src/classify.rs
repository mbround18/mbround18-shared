//! A test helper: every root field is either a tool or listed as not exposed (research R11).

use std::fmt;

use crate::error::SurfaceError;
use crate::sdl::{Index, mark, upload_paths};

/// One problem [`Classification::check`] found.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Finding {
    /// A query or mutation field is neither marked nor listed as not exposed.
    Unclassified {
        /// The root type.
        type_name: String,
        /// The field.
        field: String,
    },
    /// A subscription field is marked.
    MarkedSubscription {
        /// The field.
        field: String,
    },
    /// A marked field takes a file upload.
    UploadArgument {
        /// The root type.
        type_name: String,
        /// The field.
        field: String,
        /// The argument, as a dotted path inside input objects.
        argument: String,
    },
    /// A field is listed as not exposed and is also marked.
    NotExposedButMarked {
        /// The root type.
        type_name: String,
        /// The field.
        field: String,
    },
    /// A `not_exposed` entry names no root field (the list is stale).
    UnknownNotExposed {
        /// The entry.
        name: String,
    },
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unclassified { type_name, field } => write!(
                f,
                "{type_name}.{field} is neither marked @mcp nor listed as not exposed"
            ),
            Self::MarkedSubscription { field } => {
                write!(f, "{field} is a subscription marked @mcp")
            }
            Self::UploadArgument {
                type_name,
                field,
                argument,
            } => write!(
                f,
                "{type_name}.{field} is marked @mcp but `{argument}` is an upload"
            ),
            Self::NotExposedButMarked { type_name, field } => write!(
                f,
                "{type_name}.{field} is listed as not exposed but marked @mcp"
            ),
            Self::UnknownNotExposed { name } => {
                write!(f, "`{name}` is listed as not exposed but is no root field")
            }
        }
    }
}

/// A schema's root fields, for a test that keeps every one classified.
pub struct Classification {
    index: Index,
}

impl Classification {
    /// Read from SDL.
    ///
    /// # Errors
    /// The SDL does not parse.
    pub fn from_sdl(sdl: &str) -> Result<Self, SurfaceError> {
        Ok(Self {
            index: Index::parse(sdl)?,
        })
    }

    /// Read from an async-graphql schema.
    ///
    /// # Panics
    /// If the schema's own SDL does not parse, which would be an async-graphql bug.
    #[cfg(feature = "async-graphql")]
    #[must_use]
    pub fn from_schema<Q, M, S>(schema: &async_graphql::Schema<Q, M, S>) -> Self
    where
        Q: async_graphql::ObjectType + 'static,
        M: async_graphql::ObjectType + 'static,
        S: async_graphql::SubscriptionType + 'static,
    {
        match Self::from_sdl(&schema.sdl()) {
            Ok(c) => c,
            Err(e) => panic!("async-graphql produced SDL that does not parse: {e}"),
        }
    }

    /// Every finding, sorted. `not_exposed` lists root fields as `Type.field`.
    #[must_use]
    pub fn check(&self, not_exposed: &[&str]) -> Vec<Finding> {
        let mut findings = Vec::new();
        let mut known = Vec::new();
        let roots = [(&self.index.query, false), (&self.index.mutation, false)];
        for (root, _) in roots {
            let Some(root) = root else { continue };
            for f in self.index.fields(root).iter().map(|f| &f.node) {
                let name = f.name.node.to_string();
                let full = format!("{root}.{name}");
                let listed = not_exposed.contains(&full.as_str());
                known.push(full);
                let marked = mark(f).is_some();
                let (type_name, field) = (root.clone(), name);
                match (marked, listed) {
                    (false, false) => findings.push(Finding::Unclassified { type_name, field }),
                    (true, true) => {
                        findings.push(Finding::NotExposedButMarked { type_name, field });
                    }
                    (true, false) => {
                        for argument in upload_paths(&self.index, &f.arguments) {
                            findings.push(Finding::UploadArgument {
                                type_name: type_name.clone(),
                                field: field.clone(),
                                argument,
                            });
                        }
                    }
                    (false, true) => {}
                }
            }
        }
        if let Some(root) = &self.index.subscription {
            for f in self.index.fields(root).iter().map(|f| &f.node) {
                let full = format!("{root}.{}", f.name.node);
                if mark(f).is_some() {
                    findings.push(Finding::MarkedSubscription {
                        field: full.clone(),
                    });
                }
                known.push(full);
            }
        }
        for name in not_exposed {
            if !known.iter().any(|k| k == name) {
                findings.push(Finding::UnknownNotExposed {
                    name: (*name).to_owned(),
                });
            }
        }
        findings.sort();
        findings
    }

    /// Panic with one line per finding.
    ///
    /// # Panics
    /// When [`check`](Self::check) finds anything.
    #[track_caller]
    pub fn assert_classified(&self, not_exposed: &[&str]) {
        let findings = self.check(not_exposed);
        if !findings.is_empty() {
            let lines: Vec<String> = findings.iter().map(|f| format!("- {f}")).collect();
            panic!(
                "{} root field problem(s):\n{}",
                findings.len(),
                lines.join("\n")
            );
        }
    }
}
