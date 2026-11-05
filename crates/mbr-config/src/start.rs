//! Stable startup exit codes: 0 started, 1 other, 2 configuration, 3 dependency unavailable.

use std::error::Error;
use std::process::{ExitCode, Termination};

use crate::ConfigError;

/// Why a service failed to start. `fn main() -> Exit { run().into() }` maps it to an exit code.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StartError {
    /// Configuration could not be loaded or validated (exit 2).
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A dependency the service needs at startup is unreachable (exit 3).
    #[error("dependency {what} unavailable: {source}")]
    Dependency {
        /// Short name of the dependency: `oidc`, `postgres`, `nats`.
        what: String,
        /// The underlying error.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// Any other failure before serving (exit 1).
    #[error(transparent)]
    Other(Box<dyn Error + Send + Sync>),
}

impl StartError {
    /// Build a [`StartError::Dependency`].
    pub fn dependency(what: impl Into<String>, source: impl Error + Send + Sync + 'static) -> Self {
        Self::Dependency {
            what: what.into(),
            source: Box::new(source),
        }
    }

    /// Build a [`StartError::Other`].
    pub fn other(source: impl Error + Send + Sync + 'static) -> Self {
        Self::Other(Box::new(source))
    }

    /// Process exit code: 2 (config), 3 (dependency) or 1 (other).
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Config(_) => 2,
            Self::Dependency { .. } => 3,
            Self::Other(_) => 1,
        }
    }

    /// Stable machine-readable kind: `config`, `dependency` or `other`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "config",
            Self::Dependency { .. } => "dependency",
            Self::Other(_) => "other",
        }
    }
}

impl Termination for StartError {
    fn report(self) -> ExitCode {
        eprintln!("error: {self}");
        ExitCode::from(self.exit_code())
    }
}

/// Result of a startup routine.
pub type StartResult = Result<(), StartError>;

#[derive(Debug)]
enum ExitInner {
    Result(StartResult),
    Code(ExitCode),
}

/// Return type for `main`: carries a [`StartResult`] or a raw [`ExitCode`].
///
/// ```no_run
/// use mbr_config::{Exit, StartResult};
///
/// fn main() -> Exit { run().into() }
/// fn run() -> StartResult { Ok(()) }
/// ```
#[derive(Debug)]
#[must_use]
pub struct Exit(ExitInner);

impl Exit {
    /// Exit 0.
    pub const fn ok() -> Self {
        Self(ExitInner::Result(Ok(())))
    }

    /// Pass a raw exit code through unchanged (used for `check-config`).
    pub const fn from_code(code: ExitCode) -> Self {
        Self(ExitInner::Code(code))
    }
}

impl From<StartResult> for Exit {
    fn from(result: StartResult) -> Self {
        Self(ExitInner::Result(result))
    }
}

impl From<StartError> for Exit {
    fn from(error: StartError) -> Self {
        Self(ExitInner::Result(Err(error)))
    }
}

impl Termination for Exit {
    fn report(self) -> ExitCode {
        match self.0 {
            ExitInner::Result(Ok(())) => ExitCode::SUCCESS,
            ExitInner::Result(Err(e)) => e.report(),
            ExitInner::Code(code) => code,
        }
    }
}
