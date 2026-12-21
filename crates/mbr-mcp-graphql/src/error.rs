//! Build errors ([`SurfaceError`], [`Problem`]) and call errors ([`CallError`]).

use std::fmt;

/// Why a tool surface could not be built.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SurfaceError {
    /// The SDL does not parse.
    #[error("the schema does not parse: {0}")]
    Parse(String),
    /// One or more marks are invalid; every problem is listed, sorted by field.
    #[error("{}", ProblemList(.0))]
    Invalid(Vec<Problem>),
}

struct ProblemList<'a>(&'a [Problem]);

impl fmt::Display for ProblemList<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} problem(s) with @mcp marks:", self.0.len())?;
        for p in self.0 {
            write!(f, "\n- {p}")?;
        }
        Ok(())
    }
}

/// One invalid mark. Fields are written `Type.field`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, thiserror::Error)]
#[non_exhaustive]
pub enum Problem {
    /// The mark has no scope, or one outside `[a-z0-9:_.-]{1,64}`.
    #[error("{field}: @mcp needs a scope of 1-64 characters from [a-z0-9:_.-]")]
    MissingScope {
        /// The field.
        field: String,
    },
    /// A subscription field is marked: subscriptions are never tools.
    #[error("{field}: subscriptions can't be tools")]
    Subscription {
        /// The field.
        field: String,
    },
    /// A field outside the query and mutation root types is marked.
    #[error("{field}: only query and mutation root fields can be tools")]
    NotRoot {
        /// The field.
        field: String,
    },
    /// A marked field takes a file upload.
    #[error("{field}: argument `{argument}` is a file upload, which tools can't take")]
    Upload {
        /// The field.
        field: String,
        /// The argument, as a dotted path when inside an input object.
        argument: String,
    },
    /// Two marked fields make the same tool name.
    #[error("{first} and {second} both make the tool `{name}`")]
    DuplicateName {
        /// The tool name.
        name: String,
        /// The first field.
        first: String,
        /// The second field.
        second: String,
    },
    /// A query is marked with `writes`, which is for mutations.
    #[error("{field}: `writes` is for mutations only")]
    WritesOnQuery {
        /// The field.
        field: String,
    },
    /// `writes` is over 200 characters.
    #[error("{field}: `writes` is over 200 characters")]
    WritesTooLong {
        /// The field.
        field: String,
    },
    /// A marked field uses a type the SDL does not define.
    #[error("{field}: type `{type_name}` is not defined")]
    UnknownType {
        /// The field.
        field: String,
        /// The missing type.
        type_name: String,
    },
}

/// Why a tool call was refused before anything ran.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CallError {
    /// No such tool, or one the caller may not see.
    #[error("unknown tool `{0}`")]
    UnknownTool(String),
    /// An argument is unknown, missing or of the wrong type.
    #[error("argument `{name}`: {reason}")]
    InvalidArgument {
        /// The argument.
        name: String,
        /// What is wrong with it.
        reason: String,
    },
}

impl From<CallError> for rmcp::ErrorData {
    fn from(e: CallError) -> Self {
        Self::invalid_params(e.to_string(), None)
    }
}
