//! [`ProjectSpec`]: what to generate, validated before anything touches the disk.

use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use mbr_toolchain::Version;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::{Error, Result};

/// The upstream repository the `git` source points at.
pub const MBR_GIT_URL: &str = "https://github.com/mbround18/mbround18-shared";

/// The `mbr-*` version this generator was built with; the default `git` tag is `v<this>`.
pub const MBR_VERSION: &str = env!("CARGO_PKG_VERSION");

macro_rules! names {
    ($ty:ident { $($variant:ident => $name:literal),+ $(,)? }) => {
        impl $ty {
            /// Every variant, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The lower-case name used on the command line and in `mbr.toml`.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
        }
        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
        impl FromStr for $ty {
            type Err = Error;
            fn from_str(s: &str) -> Result<Self> {
                Self::ALL.iter().copied().find(|v| v.as_str() == s).ok_or_else(|| Error::Parse {
                    what: stringify!($ty),
                    input: s.to_owned(),
                    expected: concat!($($name, " "),+),
                })
            }
        }
    };
}

/// What sort of project to generate.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// An axum service: thin `mbr-server` binary plus a domain crate.
    Service,
    /// One library crate.
    Lib,
    /// A clap CLI that is also an MCP server (`mbr-mcp-clap`).
    Cli,
    /// A Kubernetes operator (`mbr-kube` controller, CRD subcommand, `deploy/k8s`).
    Operator,
    /// A stdio MCP server (`mbr-mcp-core`).
    Mcp,
    /// A service with a React + Vite front end (`service` plus `web`).
    Web,
}

names!(Kind { Service => "service", Lib => "lib", Cli => "cli", Operator => "operator", Mcp => "mcp", Web => "web" });

impl Kind {
    /// Whether the kind builds a binary (and so gets a `Dockerfile`).
    #[must_use]
    pub const fn has_binary(self) -> bool {
        !matches!(self, Self::Lib)
    }

    /// Whether the kind serves HTTP.
    #[must_use]
    pub const fn is_server(self) -> bool {
        matches!(self, Self::Service | Self::Web)
    }
}

/// An optional piece of wiring.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    /// `mbr-store-postgres`, migrations, a compose `postgres` service.
    Postgres,
    /// `mbr-store-mongo`, a compose `mongo` service.
    Mongo,
    /// `mbr-cache-redis`, a compose `redis` service.
    Redis,
    /// `mbr-events-nats` (`JetStream`), a compose `nats` service.
    Nats,
    /// `mbr-events-outbox` relay; implies `postgres` and `nats`.
    Outbox,
    /// `mbr-auth-axum` with OIDC login.
    Auth,
    /// A pnpm workspace with a React + Vite app, served from `--static-dir`.
    Web,
    /// A Kustomize base in `deploy/k8s`.
    K8s,
    /// OTLP export from `mbr-telemetry`.
    Otel,
    /// MCP over streamable HTTP (`mbr-mcp-http`).
    Mcp,
    /// GraphQL at `/graphql` (`mbr-graphql-axum`).
    Graphql,
    /// Runtime feature flags (`mbr-flags`).
    Flags,
}

names!(Capability {
    Postgres => "postgres", Mongo => "mongo", Redis => "redis", Nats => "nats", Outbox => "outbox",
    Auth => "auth", Web => "web", K8s => "k8s", Otel => "otel", Mcp => "mcp", Graphql => "graphql",
    Flags => "flags",
});

impl Capability {
    /// Capabilities this one needs.
    #[must_use]
    pub const fn implies(self) -> &'static [Self] {
        match self {
            Self::Outbox => &[Self::Postgres, Self::Nats],
            _ => &[],
        }
    }

    /// The capabilities a kind accepts (research R13).
    #[must_use]
    pub const fn allowed_for(kind: Kind) -> &'static [Self] {
        match kind {
            Kind::Service | Kind::Web => Self::ALL,
            Kind::Operator | Kind::Mcp => &[Self::Nats, Self::K8s, Self::Otel],
            Kind::Cli => &[Self::Otel],
            Kind::Lib => &[],
        }
    }
}

/// The licence written to `LICENSE` and `Cargo.toml`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, clap::ValueEnum,
)]
pub enum License {
    /// MIT.
    #[default]
    #[serde(rename = "mit")]
    #[value(name = "mit")]
    Mit,
    /// Apache License 2.0.
    #[serde(rename = "apache-2.0")]
    #[value(name = "apache-2.0")]
    Apache2,
    /// BSD 3-Clause.
    #[serde(rename = "bsd-3-clause")]
    #[value(name = "bsd-3-clause")]
    Bsd3,
}

names!(License { Mit => "mit", Apache2 => "apache-2.0", Bsd3 => "bsd-3-clause" });

impl License {
    /// The SPDX identifier.
    #[must_use]
    pub const fn spdx(self) -> &'static str {
        match self {
            Self::Mit => "MIT",
            Self::Apache2 => "Apache-2.0",
            Self::Bsd3 => "BSD-3-Clause",
        }
    }
}

/// Where generated projects get the `mbr-*` crates from (research R12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MbrSource {
    /// crates.io, at [`MBR_VERSION`].
    CratesIo,
    /// A git repository at a tag.
    Git {
        /// Repository URL.
        url: String,
        /// Tag, e.g. `v0.5.0`.
        tag: String,
    },
    /// A local checkout of this repository (`<dir>/crates/<crate>`).
    Path(PathBuf),
}

impl Default for MbrSource {
    fn default() -> Self {
        Self::Git {
            url: MBR_GIT_URL.to_owned(),
            tag: format!("v{MBR_VERSION}"),
        }
    }
}

impl MbrSource {
    /// The inline table for `crate` in `[workspace.dependencies]`.
    #[must_use]
    pub fn dependency_line(&self, krate: &str) -> String {
        match self {
            Self::CratesIo => format!("{{ version = \"{MBR_VERSION}\" }}"),
            Self::Git { url, tag } => format!("{{ git = \"{url}\", tag = \"{tag}\" }}"),
            Self::Path(dir) => format!(
                "{{ path = \"{}/crates/{krate}\" }}",
                dir.display().to_string().trim_end_matches('/')
            ),
        }
    }

    /// `cargo install` arguments for binary crate `bin` from this source. A local path is
    /// not visible inside a container build, so it falls back to the default git tag.
    #[must_use]
    pub fn install_args(&self, bin: &str) -> String {
        match self {
            Self::CratesIo => format!("{bin} --version {MBR_VERSION}"),
            Self::Git { url, tag } => format!("--git {url} --tag {tag} {bin}"),
            Self::Path(_) => Self::default().install_args(bin),
        }
    }

    /// `crates-io`, `git` or `path`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::CratesIo => "crates-io",
            Self::Git { .. } => "git",
            Self::Path(_) => "path",
        }
    }
}

impl fmt::Display for MbrSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CratesIo => f.write_str("crates-io"),
            Self::Git { .. } if *self == Self::default() => f.write_str("git"),
            Self::Git { url, tag } => write!(f, "git={url}@{tag}"),
            Self::Path(dir) => write!(f, "path={}", dir.display()),
        }
    }
}

impl FromStr for MbrSource {
    type Err = Error;

    /// `crates-io`, `git`, `git=URL@TAG` or `path=DIR`.
    fn from_str(s: &str) -> Result<Self> {
        let bad = || Error::Parse {
            what: "--mbr-source",
            input: s.to_owned(),
            expected: "crates-io, git, git=URL@TAG or path=DIR",
        };
        match s {
            "crates-io" => Ok(Self::CratesIo),
            "git" => Ok(Self::default()),
            _ => {
                if let Some(dir) = s.strip_prefix("path=").filter(|d| !d.is_empty()) {
                    return Ok(Self::Path(PathBuf::from(dir)));
                }
                let (url, tag) = s
                    .strip_prefix("git=")
                    .and_then(|rest| rest.rsplit_once('@'))
                    .filter(|(u, t)| !u.is_empty() && !t.is_empty())
                    .ok_or_else(bad)?;
                Ok(Self::Git {
                    url: url.to_owned(),
                    tag: tag.to_owned(),
                })
            }
        }
    }
}

/// Toolchain versions the project targets, from `mbr_toolchain::resolve`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// `rust-version` in `Cargo.toml`.
    pub rust: Version,
    /// `engines.node` (major) for `web`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<Version>,
    /// `packageManager` for `web`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pnpm: Option<Version>,
}

/// Everything a render needs. Build it, then call [`ProjectSpec::validate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSpec {
    /// Crate and directory name.
    pub name: String,
    /// Project kind.
    pub kind: Kind,
    /// Capabilities, including implied ones after validation.
    pub with: BTreeSet<Capability>,
    /// Licence.
    pub license: License,
    /// Toolchain versions.
    pub versions: Versions,
    /// Where `mbr-*` crates come from.
    pub mbr: MbrSource,
    /// The generation date (used in `LICENSE`).
    pub date: Date,
    /// Write `rust-toolchain.toml` pinning `versions.rust`.
    pub pin_toolchain: bool,
}

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut",
    "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true", "type", "unsafe",
    "use", "where", "while", "abstract", "become", "box", "do", "final", "macro", "override",
    "priv", "try", "typeof", "unsized", "virtual", "yield", "test", "core", "std", "alloc",
];

/// Check `name` against the crate-name rules.
///
/// # Errors
///
/// [`Error::InvalidName`] naming the rule broken.
pub fn validate_name(name: &str) -> Result<()> {
    let fail = |reason| {
        Err(Error::InvalidName {
            name: name.to_owned(),
            reason,
        })
    };
    if name.is_empty() || name.len() > 64 {
        return fail("must be 1 to 64 characters");
    }
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        return fail("must start with a lower-case letter");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return fail("contains a character other than a-z, 0-9, `-` or `_`");
    }
    if name.ends_with(['-', '_']) {
        return fail("must not end with `-` or `_`");
    }
    if KEYWORDS.contains(&name.replace('-', "_").as_str()) {
        return fail("is a Rust keyword or reserved crate name");
    }
    Ok(())
}

impl ProjectSpec {
    /// Check the name and capabilities, then add implied capabilities (`outbox` → `postgres`,
    /// `nats`; `--kind web` → `web`).
    ///
    /// # Errors
    ///
    /// [`Error::InvalidName`] or [`Error::Incompatible`].
    pub fn validate(mut self) -> Result<Self> {
        validate_name(&self.name)?;
        if self.kind == Kind::Web {
            self.with.insert(Capability::Web);
        }
        let allowed = Capability::allowed_for(self.kind);
        for cap in &self.with {
            if !allowed.contains(cap) {
                return Err(Error::Incompatible {
                    capability: *cap,
                    kind: self.kind,
                    allowed: allowed.to_vec(),
                });
            }
        }
        let implied: Vec<Capability> = self
            .with
            .iter()
            .flat_map(|c| c.implies().iter().copied())
            .collect();
        self.with.extend(implied);
        Ok(self)
    }

    /// `name` with `-` replaced by `_`, for Rust paths.
    #[must_use]
    pub fn snake(&self) -> String {
        self.name.replace('-', "_")
    }

    /// Whether `cap` is on.
    #[must_use]
    pub fn has(&self, cap: Capability) -> bool {
        self.with.contains(&cap)
    }
}
