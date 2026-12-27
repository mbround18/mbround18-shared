//! `mailer_from_env`: pick an adapter from `MAIL_PROVIDER`.

use mbr_config::{Lookup, ProcessEnv, Resolver};

use crate::{DynMailer, MailError, Mailbox, Result};

/// Providers compiled into this build, in the order the error message lists them.
const COMPILED: &[&str] = &[
    #[cfg(feature = "smtp")]
    "smtp",
    #[cfg(feature = "resend")]
    "resend",
    #[cfg(feature = "mem")]
    "memory",
];

/// [`mailer_from_lookup`] over the process environment.
///
/// # Errors
/// See [`mailer_from_lookup`].
pub fn mailer_from_env() -> Result<DynMailer> {
    mailer_from_lookup(ProcessEnv)
}

/// Build the mailer named by `MAIL_PROVIDER` (`smtp`, `resend` or `memory`, any case).
///
/// Reads `MAIL_FROM` always; `SMTP_URL`, `SMTP_USERNAME`, `SMTP_PASSWORD` for `smtp`;
/// `RESEND_API_KEY` for `resend`. Secrets also accept the `_FILE` and `_BASE64` forms of
/// `mbr-config`. Nothing connects here.
///
/// # Errors
/// [`MailError::Config`] when `MAIL_PROVIDER` is unset or unknown, names a provider whose
/// cargo feature is off, or a required variable is missing; [`MailError::Address`] when
/// `MAIL_FROM` does not parse.
pub fn mailer_from_lookup<L: Lookup>(lookup: L) -> Result<DynMailer> {
    let r = Resolver::from_lookup(lookup);
    let compiled = if COMPILED.is_empty() {
        "none (enable the `smtp`, `resend` or `mem` feature of mbr-mail)".to_owned()
    } else {
        COMPILED.join(", ")
    };
    let Some(provider) = r.string_opt("MAIL_PROVIDER").map_err(config)? else {
        return Err(MailError::Config(format!(
            "MAIL_PROVIDER is not set; compiled-in providers: {compiled}"
        )));
    };
    let provider = provider.trim().to_ascii_lowercase();
    let feature = match provider.as_str() {
        "smtp" => "smtp",
        "resend" => "resend",
        "memory" => "mem",
        other => {
            return Err(MailError::Config(format!(
                "unknown MAIL_PROVIDER `{other}`; compiled-in providers: {compiled}"
            )));
        }
    };
    if !COMPILED.contains(&provider.as_str()) {
        return Err(MailError::Config(format!(
            "MAIL_PROVIDER={provider} needs the `{feature}` feature of mbr-mail"
        )));
    }
    let from: Mailbox = r.string("MAIL_FROM").map_err(config)?.parse()?;
    build(&r, &provider, from)
}

fn config<E: std::fmt::Display>(e: E) -> MailError {
    MailError::Config(e.to_string())
}

// With few features on, some arguments go unused and nothing here can fail.
#[allow(
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    unused_variables
)]
fn build<L: Lookup>(r: &Resolver<L>, provider: &str, from: Mailbox) -> Result<DynMailer> {
    match provider {
        #[cfg(feature = "smtp")]
        "smtp" => {
            use secrecy::ExposeSecret;
            let url = r.secret("SMTP_URL").map_err(config)?;
            let mut cfg = crate::SmtpConfig::new(url.expose_secret(), from);
            match (
                r.string_opt("SMTP_USERNAME").map_err(config)?,
                r.secret_opt("SMTP_PASSWORD").map_err(config)?,
            ) {
                (Some(user), Some(password)) => cfg = cfg.credentials(user, password),
                (None, None) => {}
                _ => {
                    return Err(MailError::Config(
                        "SMTP_USERNAME and SMTP_PASSWORD must be set together".into(),
                    ));
                }
            }
            Ok(DynMailer::new(crate::SmtpMailer::new(cfg)?))
        }
        #[cfg(feature = "resend")]
        "resend" => {
            let key = r.secret("RESEND_API_KEY").map_err(config)?;
            Ok(DynMailer::new(crate::ResendMailer::new(
                crate::ResendConfig::new(key, from),
            )?))
        }
        #[cfg(feature = "mem")]
        "memory" => {
            tracing::warn!("MAIL_PROVIDER=memory: mail is kept in memory and never delivered");
            Ok(DynMailer::new(crate::MemoryOutbox::new()))
        }
        _ => unreachable!("provider checked against COMPILED"),
    }
}
