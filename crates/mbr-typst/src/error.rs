//! [`RenderError`]: why a render failed, without the content that caused it.

use std::time::Duration;

/// Why [`render_pdf`](crate::render_pdf) or [`TemplateSet::new`](crate::TemplateSet::new)
/// failed.
///
/// `Display` never contains a content value (FR-015): it names files, lines,
/// JSON pointers, font families and limits only, so it is safe to log. The
/// `message` fields carry typst's own wording, which can quote a value the
/// template was handed; read them while debugging, and log them only where the
/// content itself may go.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RenderError {
    /// A template failed to compile or to run, or a template set is malformed.
    /// `line` is 1-based, and 0 when the problem is not at a line (a refused
    /// path in a [`TemplateSet`](crate::TemplateSet)).
    #[error("template error in {file} at line {line}")]
    Template {
        /// The virtual path of the file (`/main.typ`).
        file: String,
        /// The 1-based line, or 0.
        line: usize,
        /// typst's message. May quote content; see the type docs.
        message: String,
    },
    /// The template could not use the content at a JSON pointer. A template
    /// reports this by panicking with `"<pointer>: <problem>"`, for example
    /// `panic("/items/3/title: expected a string")`.
    #[error("content at {path} does not fit the template")]
    Data {
        /// The JSON pointer (`/items/3/title`).
        path: String,
        /// The template's description of the problem.
        message: String,
    },
    /// A font family the template asked for is not available (system fonts
    /// never are), or a brand face could not be parsed.
    #[error("font family {family} is not available")]
    Font {
        /// The family, as the template or the brand named it.
        family: String,
    },
    /// A brand asset could not be decoded (`/logo.png`).
    #[error("asset {path} could not be decoded")]
    Asset {
        /// The virtual path of the asset.
        path: String,
    },
    /// The document laid out on more pages than `Options.max_pages`.
    #[error("the document needs {got} pages; the limit is {limit}")]
    TooManyPages {
        /// The cap.
        limit: usize,
        /// The pages laid out.
        got: usize,
    },
    /// Compilation ran past `Options.timeout`.
    #[error("the render ran past its {limit:?} limit")]
    Timeout {
        /// The cap.
        limit: Duration,
    },
    /// The document is not a key of the template set's entries.
    #[error("no template entry for document {0}")]
    UnknownDocument(String),
    /// An option or brand value the crate cannot use (a pixel density out of
    /// range, a palette key that is not `[a-z0-9-]+`).
    #[error("invalid input: {message}")]
    Input {
        /// What is wrong, in the crate's words.
        message: String,
    },
}

impl RenderError {
    /// A short, stable label for metrics and the `typst.render` span's `outcome`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Template { .. } => "template",
            Self::Data { .. } => "data",
            Self::Font { .. } => "font",
            Self::Asset { .. } => "asset",
            Self::TooManyPages { .. } => "too_many_pages",
            Self::Timeout { .. } => "timeout",
            Self::UnknownDocument(_) => "unknown_document",
            Self::Input { .. } => "input",
        }
    }

    pub(crate) fn template(file: &str, message: impl Into<String>) -> Self {
        Self::Template {
            file: file.to_owned(),
            line: 0,
            message: message.into(),
        }
    }
}
