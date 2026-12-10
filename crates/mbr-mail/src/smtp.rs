//! `SmtpMailer`: lettre over rustls, STARTTLS or implicit TLS, plaintext only to loopback.

use std::fmt;
use std::time::Duration;

use lettre::message::{Mailbox as LettreMailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{Address, AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use mbr_health::{HealthCheck, Status};
use secrecy::{ExposeSecret, SecretString};
use url::Url;

use crate::{
    MailError, Mailbox, Mailer, Message, Result, install_crypto_provider, is_loopback, traced,
};

/// Default per-command timeout.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// How the connection to the relay is protected, as derived from the URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpSecurity {
    /// `smtps://`: TLS from the first byte (port 465 by default).
    ImplicitTls,
    /// `smtp://` off loopback, or `?tls=required`: STARTTLS must succeed before any mail moves.
    StartTls,
    /// `smtp://` to loopback (a local Mailpit or relay sidecar): no TLS.
    Plaintext,
}

/// Settings for [`SmtpMailer`]. `Debug` redacts the password.
#[derive(Clone)]
pub struct SmtpConfig {
    url: String,
    from: Mailbox,
    reply_to: Option<Mailbox>,
    credentials: Option<(String, SecretString)>,
    timeout: Duration,
}

impl SmtpConfig {
    /// Relay `url` (`smtps://host[:465]` or `smtp://host[:587]`), sending as `from`.
    ///
    /// The URL must not carry credentials; use [`SmtpConfig::credentials`].
    #[must_use]
    pub fn new(url: impl Into<String>, from: Mailbox) -> Self {
        Self {
            url: url.into(),
            from,
            reply_to: None,
            credentials: None,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Authenticate with `username` and `password` (PLAIN or LOGIN, as the relay offers).
    #[must_use]
    pub fn credentials(mut self, username: impl Into<String>, password: SecretString) -> Self {
        self.credentials = Some((username.into(), password));
        self
    }

    /// Set a `Reply-To` mailbox on every message.
    #[must_use]
    pub fn reply_to(mut self, reply_to: Mailbox) -> Self {
        self.reply_to = Some(reply_to);
        self
    }

    /// Per-command timeout (connect, each SMTP exchange).
    #[must_use]
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl fmt::Debug for SmtpConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpConfig")
            .field("url", &self.url)
            .field("from", &self.from)
            .field("reply_to", &self.reply_to)
            .field("username", &self.credentials.as_ref().map(|(u, _)| u))
            .field("password", &self.credentials.as_ref().map(|_| "[REDACTED]"))
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// A [`Mailer`] over an SMTP relay. Cheap to clone; one connection per send.
#[derive(Clone)]
pub struct SmtpMailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: LettreMailbox,
    reply_to: Option<LettreMailbox>,
    security: SmtpSecurity,
}

impl fmt::Debug for SmtpMailer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpMailer")
            .field("security", &self.security)
            .finish_non_exhaustive()
    }
}

impl SmtpMailer {
    /// Build the transport. Nothing connects until the first send or health check.
    ///
    /// # Errors
    /// [`MailError::Config`] for a malformed URL, credentials in the URL, an unknown scheme or
    /// `tls` value; [`MailError::Address`] when the sender cannot be represented.
    pub fn new(config: SmtpConfig) -> Result<Self> {
        let SmtpConfig {
            url,
            from,
            reply_to,
            credentials,
            timeout,
        } = config;
        let url = Url::parse(&url)
            .map_err(|_| MailError::Config("SMTP_URL is not a valid URL".into()))?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(MailError::Config(
                "SMTP_URL must not carry credentials; set SMTP_USERNAME and SMTP_PASSWORD".into(),
            ));
        }
        let host = url
            .host_str()
            .filter(|h| !h.is_empty())
            .ok_or_else(|| MailError::Config("SMTP_URL has no host".into()))?;
        let host = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let mut tls_required = false;
        for (key, value) in url.query_pairs() {
            match (key.as_ref(), value.as_ref()) {
                ("tls", "required") => tls_required = true,
                _ => {
                    return Err(MailError::Config(
                        "SMTP_URL accepts only the query `tls=required`".into(),
                    ));
                }
            }
        }
        let (security, default_port) = match url.scheme() {
            "smtps" => (SmtpSecurity::ImplicitTls, 465),
            "smtp" if is_loopback(&host) && !tls_required => (SmtpSecurity::Plaintext, 587),
            "smtp" => (SmtpSecurity::StartTls, 587),
            _ => {
                return Err(MailError::Config(
                    "SMTP_URL scheme must be smtp or smtps".into(),
                ));
            }
        };
        install_crypto_provider();
        let tls = match security {
            SmtpSecurity::Plaintext => Tls::None,
            SmtpSecurity::StartTls | SmtpSecurity::ImplicitTls => {
                let params = TlsParameters::new(host.clone())
                    .map_err(|_| MailError::Config("cannot set up TLS for the SMTP host".into()))?;
                if security == SmtpSecurity::StartTls {
                    Tls::Required(params)
                } else {
                    Tls::Wrapper(params)
                }
            }
        };
        let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
            .port(url.port().unwrap_or(default_port))
            .tls(tls)
            .timeout(Some(timeout));
        if let Some((user, password)) = credentials {
            builder =
                builder.credentials(Credentials::new(user, password.expose_secret().to_owned()));
        }
        Ok(Self {
            transport: builder.build(),
            from: to_lettre(&from)?,
            reply_to: reply_to.as_ref().map(to_lettre).transpose()?,
            security,
        })
    }

    /// How the relay connection is protected.
    #[must_use]
    pub const fn security(&self) -> SmtpSecurity {
        self.security
    }

    async fn deliver(&self, message: Message) -> Result<()> {
        let mut builder = lettre::Message::builder()
            .from(self.from.clone())
            .subject(message.subject());
        if let Some(reply_to) = &self.reply_to {
            builder = builder.reply_to(reply_to.clone());
        }
        for to in message.to() {
            builder = builder.to(to_lettre(to)?);
        }
        let text = SinglePart::plain(message.text().to_owned());
        let email = match message.html() {
            None => builder.singlepart(text),
            Some(html) => builder.multipart(
                MultiPart::alternative()
                    .singlepart(text)
                    .singlepart(SinglePart::html(html.to_owned())),
            ),
        }
        .map_err(|_| MailError::Invalid("the message could not be encoded".into()))?;
        self.transport
            .send(email)
            .await
            .map(drop)
            .map_err(|e| classify(&e))
    }
}

fn to_lettre(mailbox: &Mailbox) -> Result<LettreMailbox> {
    let address = Address::new(mailbox.user(), mailbox.domain())
        .map_err(|_| MailError::Address("address is not accepted by SMTP".into()))?;
    Ok(LettreMailbox::new(
        mailbox.name().map(str::to_owned),
        address,
    ))
}

/// Map a lettre error without the server's reply text, which can echo addresses.
fn classify(e: &lettre::transport::smtp::Error) -> MailError {
    let code = e.status().map_or_default(|c| c.to_string());
    if e.is_permanent() {
        MailError::send(false, format!("smtp: rejected permanently ({code})"))
    } else if e.is_transient() {
        MailError::send(true, format!("smtp: rejected temporarily ({code})"))
    } else if e.is_timeout() {
        MailError::send(true, "smtp: timed out")
    } else if e.is_tls() {
        MailError::send(false, "smtp: TLS negotiation failed")
    } else if e.is_client() {
        MailError::send(
            false,
            "smtp: the relay does not offer what the client requires (e.g. STARTTLS)",
        )
    } else if e.is_response() {
        MailError::send(false, "smtp: unexpected reply from the relay")
    } else {
        MailError::send(true, "smtp: connection failed")
    }
}

impl Mailer for SmtpMailer {
    async fn send(&self, message: Message) -> Result<()> {
        traced("smtp", message.to().len(), self.deliver(message)).await
    }

    fn name(&self) -> &'static str {
        "smtp"
    }
}

impl HealthCheck for SmtpMailer {
    fn name(&self) -> &'static str {
        "mail"
    }

    /// Connects and sends `NOOP`: `Up` when the relay answers, `Down("smtp: unreachable")`
    /// otherwise. Register it as a soft check unless mail is critical to serving.
    async fn check(&self) -> Status {
        match self.transport.test_connection().await {
            Ok(true) => Status::Up,
            Ok(false) | Err(_) => Status::down("smtp: unreachable"),
        }
    }
}
