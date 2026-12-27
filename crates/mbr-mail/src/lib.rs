//! Outbound email behind one port.
//!
//! [`Mailer`] is the port; [`Message`] carries 1 to 50 recipients, a single-line subject, a
//! text body and an optional HTML body, plus Cc, Bcc, Reply-To, [`Attachment`]s, threading and
//! other headers through its `with_*` methods. Adapters sit behind features: `smtp` ([`SmtpMailer`],
//! lettre over rustls), `resend` ([`ResendMailer`], one JSON POST over reqwest) and `mem`
//! ([`MemoryOutbox`], for tests). [`mailer_from_env`] picks one from `MAIL_PROVIDER` at runtime
//! and returns a cloneable [`DynMailer`] that also implements [`mbr_health::HealthCheck`].
//!
//! Every send runs inside a `mail.send` span carrying `mail.provider`, `mail.recipients` (a
//! count) and `outcome`. Addresses, the subject and the body are never recorded.
//!
//! # Wiring example
//!
//! ```no_run
//! use mbr_mail::{Mailbox, Mailer, Message, mailer_from_env};
//!
//! async fn welcome(user: &str) -> mbr_mail::Result<()> {
//!     // MAIL_PROVIDER=smtp|resend|memory, MAIL_FROM, plus SMTP_* or RESEND_API_KEY.
//!     let mailer = mailer_from_env()?; // build once at startup; clones share the transport
//!     let to: Mailbox = user.parse()?;
//!     let message = Message::new([to], "Welcome", "Thanks for signing up.")?
//!         .with_html("<p>Thanks for signing up.</p>");
//!     mailer.send(message).await
//! }
//! ```
#![forbid(unsafe_code)]

/// The README and `llms.md` examples, compiled as doctests.
#[cfg(all(doctest, feature = "mem"))]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
pub struct ReadmeDoctests;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use mbr_health::{HealthCheck, Status};
use tracing::Instrument;

mod attachment;
mod error;
mod message;
mod select;

#[cfg(feature = "mem")]
mod mem;
#[cfg(feature = "resend")]
mod resend;
#[cfg(feature = "smtp")]
mod smtp;

pub use attachment::{Attachment, MAX_ATTACHMENT_BYTES};
pub use error::{MailError, Result};
#[cfg(feature = "mem")]
pub use mem::MemoryOutbox;
pub use message::{MAX_RECIPIENTS, Mailbox, Message};
#[cfg(feature = "resend")]
pub use resend::{RESEND_BASE_URL, ResendConfig, ResendMailer};
pub use select::{mailer_from_env, mailer_from_lookup};
#[cfg(feature = "smtp")]
pub use smtp::{SmtpConfig, SmtpMailer, SmtpSecurity};

/// Sends one [`Message`]. Implementations are cheap to share across tasks.
pub trait Mailer: Send + Sync {
    /// Deliver `message` to the provider.
    ///
    /// # Errors
    /// [`MailError::Send`] when the provider refuses or cannot be reached;
    /// [`MailError::Address`] when the provider cannot represent an address.
    fn send(&self, message: Message) -> impl Future<Output = Result<()>> + Send;

    /// The provider name recorded on the `mail.send` span: `smtp`, `resend` or `memory`.
    fn name(&self) -> &'static str;
}

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Object-safe form of [`Mailer`] plus [`HealthCheck`], implemented for every type that has
/// both. Use [`DynMailer`] rather than this trait directly.
pub trait MailerDyn: Send + Sync {
    /// See [`Mailer::send`], boxed.
    fn send_dyn(&self, message: Message) -> BoxFuture<'_, Result<()>>;
    /// See [`Mailer::name`].
    fn provider(&self) -> &'static str;
    /// See [`HealthCheck::check`], boxed.
    fn check_dyn(&self) -> BoxFuture<'_, Status>;
}

impl<T: Mailer + HealthCheck> MailerDyn for T {
    fn send_dyn(&self, message: Message) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.send(message))
    }
    fn provider(&self) -> &'static str {
        Mailer::name(self)
    }
    fn check_dyn(&self) -> BoxFuture<'_, Status> {
        Box::pin(self.check())
    }
}

/// A type-erased, cloneable [`Mailer`] for application state. Its health check is named `mail`.
#[derive(Clone)]
pub struct DynMailer(Arc<dyn MailerDyn>);

impl DynMailer {
    /// Erase `mailer`.
    pub fn new<M: Mailer + HealthCheck + 'static>(mailer: M) -> Self {
        Self(Arc::new(mailer))
    }

    /// The provider behind this mailer (`smtp`, `resend` or `memory`). Same as
    /// [`Mailer::name`]; inherent so it does not clash with [`HealthCheck::name`].
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.0.provider()
    }

    /// Share an already-boxed mailer.
    #[must_use]
    pub fn from_arc(mailer: Arc<dyn MailerDyn>) -> Self {
        Self(mailer)
    }
}

impl std::fmt::Debug for DynMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DynMailer")
            .field(&self.0.provider())
            .finish()
    }
}

impl Mailer for DynMailer {
    fn send(&self, message: Message) -> impl Future<Output = Result<()>> + Send {
        self.0.send_dyn(message)
    }
    fn name(&self) -> &'static str {
        self.0.provider()
    }
}

impl HealthCheck for DynMailer {
    fn name(&self) -> &'static str {
        "mail"
    }
    fn check(&self) -> impl Future<Output = Status> + Send {
        self.0.check_dyn()
    }
}

/// Run `send` inside the `mail.send` span and record its outcome.
#[cfg_attr(
    not(any(feature = "mem", feature = "smtp", feature = "resend")),
    allow(dead_code)
)]
async fn traced<F>(provider: &'static str, recipients: usize, send: F) -> Result<()>
where
    F: Future<Output = Result<()>> + Send,
{
    let span = tracing::info_span!(
        "mail.send",
        mail.provider = provider,
        mail.recipients = recipients,
        outcome = tracing::field::Empty,
    );
    let result = send.instrument(span.clone()).await;
    let outcome = match &result {
        Ok(()) => "sent",
        Err(e) if e.is_retryable() => "retryable",
        Err(_) => "failed",
    };
    span.record("outcome", outcome);
    result
}

/// reqwest and lettre take the process-wide rustls provider when one is installed; this
/// workspace standardises on aws-lc-rs. Installing fails only when a provider is already set,
/// which is just as good.
#[cfg(any(feature = "smtp", feature = "resend"))]
fn install_crypto_provider() {
    drop(rustls::crypto::aws_lc_rs::default_provider().install_default());
}

/// `localhost`, `127.0.0.0/8` or `::1` (with or without IPv6 brackets).
#[cfg(any(feature = "smtp", feature = "resend"))]
fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}
