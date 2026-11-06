//! Process-wide rendering choices: body shape and RFC 9457 `type` URIs.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Shape of the JSON error body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ErrorFormat {
    /// `{"error":"...","code":"...","requestId":"..."}` as `application/json`.
    #[default]
    Simple,
    /// RFC 9457 problem details as `application/problem+json`.
    Problem,
}

static DEFAULT_FORMAT: OnceLock<ErrorFormat> = OnceLock::new();
static PROBLEM_TYPES: OnceLock<ProblemTypes> = OnceLock::new();

/// Set the process-wide default format once, at startup.
///
/// # Errors
/// Returns the format that is already installed when called a second time.
pub fn set_default_format(f: ErrorFormat) -> Result<(), ErrorFormat> {
    DEFAULT_FORMAT.set(f).map_err(|_| default_format())
}

/// The process-wide default format ([`ErrorFormat::Simple`] unless set).
#[must_use]
pub fn default_format() -> ErrorFormat {
    DEFAULT_FORMAT.get().copied().unwrap_or_default()
}

/// `code` → RFC 9457 `type` URI. Codes without an entry render as `about:blank`.
#[derive(Clone, Debug, Default)]
pub struct ProblemTypes(BTreeMap<&'static str, Cow<'static, str>>);

impl ProblemTypes {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Map `code` to `uri`.
    #[must_use]
    pub fn with(mut self, code: &'static str, uri: impl Into<Cow<'static, str>>) -> Self {
        self.0.insert(code, uri.into());
        self
    }

    /// The `type` URI for `code`.
    #[must_use]
    pub fn get(&self, code: &str) -> &str {
        self.0.get(code).map_or("about:blank", Cow::as_ref)
    }
}

/// Install the process-wide [`ProblemTypes`] once, at startup.
///
/// # Errors
/// Returns `t` back when a table is already installed.
pub fn set_problem_types(t: ProblemTypes) -> Result<(), ProblemTypes> {
    PROBLEM_TYPES.set(t)
}

pub(crate) fn problem_type(code: &str) -> &str {
    PROBLEM_TYPES.get().map_or("about:blank", |t| t.get(code))
}
