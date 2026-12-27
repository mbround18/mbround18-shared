//! `Mailbox` and `Message`, validated on construction.

use std::fmt;
use std::str::FromStr;

use crate::{Attachment, MAX_ATTACHMENT_BYTES, MailError, Result};

/// The most recipients one [`Message`] may carry, counting To, Cc and Bcc together; larger
/// sends are bulk mail.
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

/// Headers [`Message::with_header`] refuses, because the crate, the adapter or the relay sets
/// them. `Content-*` and `Resent-*` are refused too.
const RESERVED_HEADERS: &[&str] = &[
    "bcc",
    "cc",
    "date",
    "dkim-signature",
    "from",
    "in-reply-to",
    "message-id",
    "mime-version",
    "received",
    "references",
    "reply-to",
    "return-path",
    "sender",
    "subject",
    "to",
];

/// One email: 1 to [`MAX_RECIPIENTS`] recipients, a single-line subject and a text body.
///
/// The `with_*` methods add everything else. The sender is adapter configuration unless
/// [`Message::with_from`] says otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    from: Option<Mailbox>,
    reply_to: Option<Mailbox>,
    to: Vec<Mailbox>,
    cc: Vec<Mailbox>,
    bcc: Vec<Mailbox>,
    subject: String,
    text: String,
    html: Option<String>,
    attachments: Vec<Attachment>,
    in_reply_to: Option<String>,
    references: Vec<String>,
    headers: Vec<(String, String)>,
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
        let subject = subject.into();
        if subject.contains(['\r', '\n']) {
            return Err(MailError::Invalid("subject contains a line break".into()));
        }
        Self {
            from: None,
            reply_to: None,
            to,
            cc: Vec::new(),
            bcc: Vec::new(),
            subject,
            text: text.into(),
            html: None,
            attachments: Vec::new(),
            in_reply_to: None,
            references: Vec::new(),
            headers: Vec::new(),
        }
        .within_cap()
    }

    fn within_cap(self) -> Result<Self> {
        let count = self.recipient_count();
        if count > MAX_RECIPIENTS {
            return Err(MailError::Address(format!(
                "{count} recipients is over the cap of {MAX_RECIPIENTS}"
            )));
        }
        Ok(self)
    }

    /// Add an HTML alternative to the text body.
    #[must_use]
    pub fn with_html(mut self, html: impl Into<String>) -> Self {
        self.html = Some(html.into());
        self
    }

    /// Where a reply goes, instead of the sender. Wins over the adapter's own Reply-To.
    #[must_use]
    pub fn with_reply_to(mut self, reply_to: Mailbox) -> Self {
        self.reply_to = Some(reply_to);
        self
    }

    /// Send as `from` instead of the adapter's sender. The provider must allow the address;
    /// never pass one a visitor typed, use [`Message::with_reply_to`] for that.
    #[must_use]
    pub fn with_from(mut self, from: Mailbox) -> Self {
        self.from = Some(from);
        self
    }

    /// Add copy recipients, whom everyone can see.
    ///
    /// # Errors
    /// [`MailError::Address`] when To, Cc and Bcc together pass [`MAX_RECIPIENTS`].
    pub fn with_cc(mut self, cc: impl IntoIterator<Item = Mailbox>) -> Result<Self> {
        self.cc.extend(cc);
        self.within_cap()
    }

    /// Add blind copy recipients, whom nobody else can see.
    ///
    /// # Errors
    /// [`MailError::Address`] when To, Cc and Bcc together pass [`MAX_RECIPIENTS`].
    pub fn with_bcc(mut self, bcc: impl IntoIterator<Item = Mailbox>) -> Result<Self> {
        self.bcc.extend(bcc);
        self.within_cap()
    }

    /// Attach a file, or show it in the HTML body if it is [`Attachment::inline`].
    ///
    /// # Errors
    /// [`MailError::Invalid`] when all attachments together pass [`MAX_ATTACHMENT_BYTES`], or
    /// two inline ones share a content id.
    pub fn with_attachment(mut self, attachment: Attachment) -> Result<Self> {
        let total: usize = self.attachments.iter().map(|a| a.content().len()).sum();
        if total + attachment.content().len() > MAX_ATTACHMENT_BYTES {
            return Err(MailError::Invalid(format!(
                "attachments are over the cap of {MAX_ATTACHMENT_BYTES} bytes"
            )));
        }
        if attachment.content_id().is_some()
            && self
                .attachments
                .iter()
                .any(|a| a.content_id() == attachment.content_id())
        {
            return Err(MailError::Invalid(
                "two attachments share a content id".into(),
            ));
        }
        self.attachments.push(attachment);
        Ok(self)
    }

    /// The Message-ID this one answers, `<left@right>`.
    ///
    /// # Errors
    /// [`MailError::Invalid`] when `id` is not a Message-ID.
    pub fn with_in_reply_to(mut self, id: impl Into<String>) -> Result<Self> {
        self.in_reply_to = Some(message_id(id.into())?);
        Ok(self)
    }

    /// The Message-IDs of the conversation so far, oldest first. Several messages that all name
    /// one made-up id, such as `<order-42@example.org>`, are grouped by most mail apps.
    ///
    /// # Errors
    /// [`MailError::Invalid`] when one is not a Message-ID, or there are more than 50.
    pub fn with_references<I>(mut self, ids: I) -> Result<Self>
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        for id in ids {
            self.references.push(message_id(id.into())?);
        }
        if self.references.len() > 50 {
            return Err(MailError::Invalid("more than 50 references".into()));
        }
        Ok(self)
    }

    /// Set any other header, such as `List-Unsubscribe` or `Auto-Submitted`.
    ///
    /// # Errors
    /// [`MailError::Invalid`] for a name that is malformed, already set, or that the crate or
    /// the relay sets (address, subject, threading, `Content-*` and `Resent-*` headers), and
    /// for a value that is empty, over 998 bytes or holds a control character.
    pub fn with_header(
        mut self,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> Result<Self> {
        let (name, value) = (name.into(), value.into());
        let bad = |why: &str| Err(MailError::Invalid(format!("header {why}")));
        if name.is_empty()
            || name.len() > 76
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return bad("name is not usable");
        }
        let lower = name.to_ascii_lowercase();
        if RESERVED_HEADERS.contains(&lower.as_str())
            || lower.starts_with("content-")
            || lower.starts_with("resent-")
        {
            return bad("is one the crate or the relay sets");
        }
        if self
            .headers
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case(&name))
        {
            return bad("is already set");
        }
        if value.trim().is_empty() || value.len() > 998 || value.contains(char::is_control) {
            return bad("value is empty, too long or contains a control character");
        }
        self.headers.push((name, value));
        Ok(self)
    }

    /// The sender, when it isn't the adapter's.
    #[must_use]
    pub const fn from(&self) -> Option<&Mailbox> {
        self.from.as_ref()
    }

    /// Where a reply goes, when the message says so itself.
    #[must_use]
    pub const fn reply_to(&self) -> Option<&Mailbox> {
        self.reply_to.as_ref()
    }

    /// The main recipients, in order.
    #[must_use]
    pub fn to(&self) -> &[Mailbox] {
        &self.to
    }

    /// The copy recipients, in order.
    #[must_use]
    pub fn cc(&self) -> &[Mailbox] {
        &self.cc
    }

    /// The blind copy recipients, in order.
    #[must_use]
    pub fn bcc(&self) -> &[Mailbox] {
        &self.bcc
    }

    /// To, Cc and Bcc together.
    #[must_use]
    pub const fn recipient_count(&self) -> usize {
        self.to.len() + self.cc.len() + self.bcc.len()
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

    /// The attachments, in order.
    #[must_use]
    pub fn attachments(&self) -> &[Attachment] {
        &self.attachments
    }

    /// The Message-ID this one answers, if any.
    #[must_use]
    pub fn in_reply_to(&self) -> Option<&str> {
        self.in_reply_to.as_deref()
    }

    /// The Message-IDs of the conversation, oldest first.
    #[must_use]
    pub fn references(&self) -> &[String] {
        &self.references
    }

    /// The extra headers, in order.
    pub fn headers(&self) -> impl Iterator<Item = (&str, &str)> {
        self.headers.iter().map(|(n, v)| (n.as_str(), v.as_str()))
    }
}

/// `<left@right>`, printable ASCII without spaces, up to 250 characters.
fn message_id(id: String) -> Result<String> {
    let ok = id.len() <= 250
        && id
            .strip_prefix('<')
            .and_then(|i| i.strip_suffix('>'))
            .and_then(|i| i.split_once('@'))
            .is_some_and(|(left, right)| {
                let usable = |part: &str| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_graphic() && !b"<>@".contains(&b))
                };
                usable(left) && usable(right)
            });
    if ok {
        Ok(id)
    } else {
        Err(MailError::Invalid(
            "a message id must look like <left@right>".into(),
        ))
    }
}
