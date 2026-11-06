//! [`Tool`]: the tools `mbr` knows how to find and judge.

use std::{fmt, str::FromStr};

use serde::Serialize;

use crate::{LineShape, Policy};

/// A tool on the developer's machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Tool {
    /// `rustc`.
    Rustc,
    /// `cargo`.
    Cargo,
    /// `node`.
    Node,
    /// `pnpm`.
    Pnpm,
    /// `docker` (engine/CLI).
    Docker,
    /// `kubectl`.
    Kubectl,
    /// `kustomize`.
    Kustomize,
    /// `kubeconform`.
    Kubeconform,
    /// `sops`.
    Sops,
    /// `psql` (PostgreSQL client).
    Psql,
    /// `nats` (natscli).
    Nats,
}

/// Where a tool's release data comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedKey {
    /// An endoflife.date product.
    EndOfLife(&'static str),
    /// GitHub releases of `repo`, tags starting with `prefix` (then an optional `v`).
    Github {
        /// `owner/name`.
        repo: &'static str,
        /// Tag prefix to select and strip (`kustomize/`), or `""`.
        prefix: &'static str,
    },
}

impl FeedKey {
    /// File stem used for the embedded snapshot and the cache: `nodejs`, `sops`.
    #[must_use]
    pub fn stem(self) -> &'static str {
        match self {
            Self::EndOfLife(product) => product,
            Self::Github { repo, .. } => repo.rsplit('/').next().unwrap_or(repo),
        }
    }
}

impl Tool {
    /// Every tool, in report order.
    pub const ALL: [Self; 11] = [
        Self::Rustc,
        Self::Cargo,
        Self::Node,
        Self::Pnpm,
        Self::Docker,
        Self::Kubectl,
        Self::Kustomize,
        Self::Kubeconform,
        Self::Sops,
        Self::Psql,
        Self::Nats,
    ];

    /// The executable name.
    #[must_use]
    pub const fn program(self) -> &'static str {
        match self {
            Self::Rustc => "rustc",
            Self::Cargo => "cargo",
            Self::Node => "node",
            Self::Pnpm => "pnpm",
            Self::Docker => "docker",
            Self::Kubectl => "kubectl",
            Self::Kustomize => "kustomize",
            Self::Kubeconform => "kubeconform",
            Self::Sops => "sops",
            Self::Psql => "psql",
            Self::Nats => "nats",
        }
    }

    /// The arguments that print the version.
    #[must_use]
    pub const fn version_args(self) -> &'static [&'static str] {
        match self {
            Self::Kubectl => &["version", "--client"],
            Self::Kustomize => &["version"],
            Self::Kubeconform => &["-v"],
            _ => &["--version"],
        }
    }

    /// The name used in messages: `rust` for rustc and cargo, `postgres` for psql.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Rustc | Self::Cargo => "rust",
            Self::Psql => "postgres",
            other => other.program(),
        }
    }

    /// Where release data comes from.
    #[must_use]
    pub const fn feed(self) -> FeedKey {
        match self {
            Self::Rustc | Self::Cargo => FeedKey::EndOfLife("rust"),
            Self::Node => FeedKey::EndOfLife("nodejs"),
            Self::Pnpm => FeedKey::EndOfLife("pnpm"),
            Self::Docker => FeedKey::EndOfLife("docker-engine"),
            Self::Kubectl => FeedKey::EndOfLife("kubernetes"),
            Self::Psql => FeedKey::EndOfLife("postgresql"),
            Self::Kustomize => FeedKey::Github {
                repo: "kubernetes-sigs/kustomize",
                prefix: "kustomize/",
            },
            Self::Kubeconform => FeedKey::Github {
                repo: "yannh/kubeconform",
                prefix: "",
            },
            Self::Sops => FeedKey::Github {
                repo: "getsops/sops",
                prefix: "",
            },
            Self::Nats => FeedKey::Github {
                repo: "nats-io/natscli",
                prefix: "",
            },
        }
    }

    /// How release lines are named.
    #[must_use]
    pub const fn line_shape(self) -> LineShape {
        match self {
            Self::Rustc | Self::Cargo | Self::Kubectl => LineShape::MajorMinor,
            _ => LineShape::Major,
        }
    }

    /// The default support policy (research R9).
    #[must_use]
    pub const fn policy(self) -> Policy {
        Policy::for_tool(self, Policy::DEFAULT_RUST_MAX_BEHIND)
    }

    /// Only rustc and cargo are required; everything else is used by some optional target.
    #[must_use]
    pub const fn optional(self) -> bool {
        !matches!(self, Self::Rustc | Self::Cargo)
    }

    /// What needs it.
    #[must_use]
    pub const fn used_by(self) -> &'static str {
        match self {
            Self::Rustc | Self::Cargo => "every build",
            Self::Node | Self::Pnpm => "web apps and TS packages",
            Self::Docker => "make docker and integration tests",
            Self::Kubectl | Self::Kustomize | Self::Kubeconform => "make k8s-check",
            Self::Sops => "encrypted k8s secrets",
            Self::Psql => "database work",
            Self::Nats => "inspecting NATS streams",
        }
    }

    /// How to install it.
    #[must_use]
    pub const fn install_hint(self) -> &'static str {
        match self {
            Self::Rustc | Self::Cargo => "https://rustup.rs",
            Self::Node => "https://nodejs.org (or fnm/volta), an LTS line",
            Self::Pnpm => "corepack enable pnpm",
            Self::Docker => "https://docs.docker.com/engine/install/",
            Self::Kubectl => "https://kubernetes.io/docs/tasks/tools/",
            Self::Kustomize => "https://kubectl.docs.kubernetes.io/installation/kustomize/",
            Self::Kubeconform => "go install github.com/yannh/kubeconform/cmd/kubeconform@latest",
            Self::Sops => "https://github.com/getsops/sops/releases",
            Self::Psql => "your distribution's postgresql-client package",
            Self::Nats => "https://github.com/nats-io/natscli/releases",
        }
    }
}

impl fmt::Display for Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.program())
    }
}

impl FromStr for Tool {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|t| t.program().eq_ignore_ascii_case(s.trim()))
            .ok_or_else(|| format!("unknown tool {s:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for tool in Tool::ALL {
            assert_eq!(tool.to_string().parse::<Tool>(), Ok(tool));
        }
        assert_eq!(Tool::Kustomize.feed().stem(), "kustomize");
        assert_eq!(Tool::Cargo.feed().stem(), "rust");
    }
}
