//! The model port: anything that turns messages (text and PNG images) into text.

use std::future::Future;
use std::pin::Pin;

use bytes::Bytes;

use crate::{CancellationToken, Result};

/// A boxed future, so [`LanguageModel`] stays object-safe.
pub type ModelFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Who says a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Role {
    /// Instructions.
    System,
    /// The request.
    User,
    /// The model's earlier answer.
    Assistant,
}

/// One part of a message.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Part {
    /// Text.
    Text(String),
    /// A PNG image.
    Png(Bytes),
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.debug_tuple("Text").field(&text.chars().count()).finish(),
            Self::Png(png) => f.debug_tuple("Png").field(&png.len()).finish(),
        }
    }
}

/// A message to a [`LanguageModel`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Message {
    /// Who says it.
    pub role: Role,
    /// What it says, in order.
    pub parts: Vec<Part>,
}

impl Message {
    /// A message of one text part.
    pub fn new(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            parts: vec![Part::Text(text.into())],
        }
    }

    /// A system message.
    pub fn system(text: impl Into<String>) -> Self {
        Self::new(Role::System, text)
    }

    /// A user message.
    pub fn user(text: impl Into<String>) -> Self {
        Self::new(Role::User, text)
    }

    /// An assistant message.
    pub fn assistant(text: impl Into<String>) -> Self {
        Self::new(Role::Assistant, text)
    }

    /// Adds a PNG image after the parts so far.
    #[must_use]
    pub fn with_png(mut self, png: Bytes) -> Self {
        self.parts.push(Part::Png(png));
        self
    }

    /// The text parts, joined by blank lines.
    #[must_use]
    pub fn text(&self) -> String {
        self.parts
            .iter()
            .filter_map(|p| match p {
                Part::Text(t) => Some(t.as_str()),
                Part::Png(_) => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// The images.
    pub fn pngs(&self) -> impl Iterator<Item = &Bytes> {
        self.parts.iter().filter_map(|p| match p {
            Part::Png(png) => Some(png),
            Part::Text(_) => None,
        })
    }
}

/// A language model, local or remote. The critic must accept images.
pub trait LanguageModel: Send + Sync {
    /// A label for provenance, such as the model's name.
    fn label(&self) -> String;

    /// Whether the model answers. The default says it does.
    ///
    /// # Errors
    /// [`SvgError::Unreachable`](crate::SvgError::Unreachable) when it does not.
    fn health(&self) -> ModelFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    /// The model's answer to `messages`. Returns promptly after `cancel`.
    ///
    /// # Errors
    /// - [`SvgError::Unreachable`](crate::SvgError::Unreachable) or
    ///   [`SvgError::Timeout`](crate::SvgError::Timeout) from the transport;
    /// - [`SvgError::BadOutput`](crate::SvgError::BadOutput) for an unusable answer;
    /// - [`SvgError::Cancelled`](crate::SvgError::Cancelled).
    fn complete(
        &self,
        messages: Vec<Message>,
        cancel: CancellationToken,
    ) -> ModelFuture<'_, Result<String>>;
}
