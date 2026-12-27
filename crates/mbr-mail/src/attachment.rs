//! `Attachment`: a file sent with a message, validated on construction.

use std::fmt;
use std::sync::Arc;

use crate::{MailError, Result};

/// The most attachment bytes one message may carry, before encoding. Base64 adds a third, and
/// large providers refuse much more.
pub const MAX_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;

/// A file sent with a [`Message`](crate::Message). Clones share the bytes, and `Debug` shows
/// only their size.
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    filename: String,
    content_type: String,
    content: Arc<[u8]>,
    content_id: Option<String>,
}

impl Attachment {
    /// A file named `filename` of `content_type`, such as `application/pdf` or
    /// `text/calendar; method=REQUEST`.
    ///
    /// # Errors
    /// [`MailError::Invalid`] for a file name that is empty, over 255 bytes or holds a path
    /// separator, quote or control character; a content type that isn't `type/subtype`, or is
    /// `multipart/*` or `message/*`; or more than [`MAX_ATTACHMENT_BYTES`].
    pub fn new(
        filename: impl Into<String>,
        content_type: impl Into<String>,
        content: impl Into<Vec<u8>>,
    ) -> Result<Self> {
        let (filename, content_type) = (filename.into(), content_type.into());
        if filename.trim().is_empty()
            || filename.len() > 255
            || filename.contains(|c: char| c.is_control() || matches!(c, '/' | '\\' | '"'))
        {
            return Err(MailError::Invalid(
                "attachment file name is empty, too long or has a character that is not allowed"
                    .into(),
            ));
        }
        if !is_content_type(&content_type) {
            return Err(MailError::Invalid(
                "attachment content type is not a usable type/subtype".into(),
            ));
        }
        let content: Vec<u8> = content.into();
        if content.len() > MAX_ATTACHMENT_BYTES {
            return Err(MailError::Invalid(format!(
                "attachment is over the cap of {MAX_ATTACHMENT_BYTES} bytes"
            )));
        }
        Ok(Self {
            filename,
            content_type,
            content: content.into(),
            content_id: None,
        })
    }

    /// Show this file inside the HTML body, where `<img src="cid:{content_id}">` refers to it.
    ///
    /// # Errors
    /// [`MailError::Invalid`] unless `content_id` is 1 to 127 letters, digits, `.`, `_`, `-`
    /// or `@`.
    pub fn inline(mut self, content_id: impl Into<String>) -> Result<Self> {
        let id = content_id.into();
        if id.is_empty()
            || id.len() > 127
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-@".contains(&b))
        {
            return Err(MailError::Invalid(
                "attachment content id is empty, too long or has a character that is not allowed"
                    .into(),
            ));
        }
        self.content_id = Some(id);
        Ok(self)
    }

    /// The file name.
    #[must_use]
    pub fn filename(&self) -> &str {
        &self.filename
    }

    /// The content type.
    #[must_use]
    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    /// The bytes.
    #[must_use]
    pub fn content(&self) -> &[u8] {
        &self.content
    }

    /// The id the HTML refers to, for an inline file.
    #[must_use]
    pub fn content_id(&self) -> Option<&str> {
        self.content_id.as_deref()
    }
}

impl fmt::Debug for Attachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Attachment")
            .field("bytes", &self.content.len())
            .field("inline", &self.content_id.is_some())
            .finish_non_exhaustive()
    }
}

/// `type/subtype` with optional `; key=value` parameters, on one ASCII line.
fn is_content_type(value: &str) -> bool {
    let token = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
    };
    let mut parts = value.split(';');
    let essence = parts.next().unwrap_or_default().trim();
    let Some((kind, subtype)) = essence.split_once('/') else {
        return false;
    };
    value.len() <= 255
        && token(kind)
        && token(subtype)
        && !["multipart", "message"]
            .iter()
            .any(|k| kind.eq_ignore_ascii_case(k))
        && parts.all(|p| {
            p.trim().split_once('=').is_some_and(|(key, v)| {
                token(key)
                    && token(
                        v.strip_prefix('"')
                            .and_then(|v| v.strip_suffix('"'))
                            .unwrap_or(v),
                    )
            })
        })
}
