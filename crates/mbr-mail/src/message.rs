//! `Mailbox` and `Message`, validated on construction.

use std::fmt;
use std::str::FromStr;

use crate::{MailError, Result};

/// The most recipients one [`Message`] may carry; larger sends are bulk mail.
pub const MAX_RECIPIENTS: usize = 50;

/// Characters that force a display name into quotes.
const NAME_SPECIALS: &[char] = &['(', ')', '<', '>', '[', ']', ':', ';', '@', '\\', ',', '.'];

/// An email address with an optional display name, e.g. `App <no-reply@example.org>`.
///
/// Parsing is deliberately strict: no comments, no quoted local parts, no line breaks.
/// Errors never echo the input.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Mailbox {
    name: Option<String>,
    email: String,
}

impl Mailbox {
    /// A mailbox from parts.
    ///
    /// # Errors
    /// [`MailError::Address`] when the address or the name is not usable.
    pub fn new(name: Option<&str>, email: &str) -> Result<Self> {
        if name.is_some_and(|n| {
            n.chars()
                .any(|c| c.is_control() || matches!(c, '"' | '<' | '>'))
        }) {
            return Err(MailError::Address(
                "display name contains a control character, quote or angle bracket".into(),
            ));
        }
        let name = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned);
        check_email(email)?;
        Ok(Self {
            name,
            email: email.to_owned(),
        })
    }

    /// The bare address, `user@domain`.
    #[must_use]
    pub fn email(&self) -> &str {
        &self.email
    }

    /// The display name, if any.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The part before the `@`.
    #[must_use]
    pub fn user(&self) -> &str {
        self.email.rsplit_once('@').map_or("", |(u, _)| u)
    }

    /// The part after the `@`.
    #[must_use]
    pub fn domain(&self) -> &str {
        self.email.rsplit_once('@').map_or("", |(_, d)| d)
    }
}

fn check_email(email: &str) -> Result<()> {
    let bad = |why: &str| Err(MailError::Address(format!("address {why}")));
    if email.is_empty() || email.len() > 254 {
        return bad("is empty or longer than 254 characters");
    }
    if email
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || "<>\"(),;:[]\\".contains(c))
    {
        return bad("contains whitespace or a character that is not allowed");
    }
    let Some((user, domain)) = email.split_once('@') else {
        return bad("has no @");
    };
    if domain.contains('@') {
        return bad("has more than one @");
    }
    if user.is_empty() || user.len() > 64 {
        return bad("has an empty or over-long local part");
    }
    if domain.is_empty()
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
        || user.starts_with('.')
        || user.ends_with('.')
        || user.contains("..")
    {
        return bad("has a malformed local part or domain");
    }
    Ok(())
}

impl FromStr for Mailbox {
    type Err = MailError;

    fn from_str(s: &str) -> Result<Self> {
        let s = s.trim();
        if let Some(rest) = s.strip_suffix('>') {
            let Some((name, email)) = rest.rsplit_once('<') else {
                return Err(MailError::Address("unbalanced angle brackets".into()));
            };
            let name = name.trim_matches(' ');
            let name = name
                .strip_prefix('"')
                .and_then(|n| n.strip_suffix('"'))
                .unwrap_or(name);
            return Self::new(Some(name), email);
        }
        if s.contains('<') {
            return Err(MailError::Address("unbalanced angle brackets".into()));
        }
        Self::new(None, s)
    }
}

impl fmt::Display for Mailbox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.name {
            None => f.write_str(&self.email),
            Some(n) if n.contains(NAME_SPECIALS) => write!(f, "\"{n}\" <{}>", self.email),
            Some(n) => write!(f, "{n} <{}>", self.email),
        }
    }
}

/// One email: 1 to [`MAX_RECIPIENTS`] recipients, a single-line subject, a text body and
/// an optional HTML alternative. The sender is adapter configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    to: Vec<Mailbox>,
    subject: String,
    text: String,
    html: Option<String>,
}

impl Message {
    /// A plain-text message.
    ///
    /// # Errors
    /// [`MailError::Address`] for an empty recipient list or more than [`MAX_RECIPIENTS`];
    /// [`MailError::Invalid`] for a subject containing CR or LF.
    pub fn new(
        to: impl IntoIterator<Item = Mailbox>,
        subject: impl Into<String>,
        text: impl Into<String>,
    ) -> Result<Self> {
        let to: Vec<Mailbox> = to.into_iter().collect();
        if to.is_empty() {
            return Err(MailError::Address(
                "a message needs at least one recipient".into(),
            ));
        }
        if to.len() > MAX_RECIPIENTS {
            return Err(MailError::Address(format!(
                "{} recipients is over the cap of {MAX_RECIPIENTS}",
                to.len()
            )));
        }
        let subject = subject.into();
        if subject.contains(['\r', '\n']) {
            return Err(MailError::Invalid("subject contains a line break".into()));
        }
        Ok(Self {
            to,
            subject,
            text: text.into(),
            html: None,
        })
    }

    /// Add an HTML alternative to the text body.
    #[must_use]
    pub fn with_html(mut self, html: impl Into<String>) -> Self {
        self.html = Some(html.into());
        self
    }

    /// The recipients, in order.
    #[must_use]
    pub fn to(&self) -> &[Mailbox] {
        &self.to
    }

    /// The subject line.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// The plain-text body.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The HTML body, if any.
    #[must_use]
    pub fn html(&self) -> Option<&str> {
        self.html.as_deref()
    }
}
