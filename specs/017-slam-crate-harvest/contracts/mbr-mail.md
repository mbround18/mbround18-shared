# Contract: mbr-mail

```rust
pub trait Mailer: Send + Sync {
    fn send(&self, message: Message) -> impl Future<Output = Result<(), MailError>> + Send;
    fn name(&self) -> &'static str;
}
pub type DynMailer = Arc<dyn DynMailerTrait>; // object-safe wrapper, like DynBlobStore

#[cfg(feature = "smtp")]   pub struct SmtpMailer;   // SmtpMailer::new(SmtpConfig) -> Result<Self>
#[cfg(feature = "resend")] pub struct ResendMailer; // ResendMailer::new(ResendConfig) -> Result<Self>
#[cfg(feature = "mem")]    pub struct MemoryOutbox; // ::new(), sent(), fail_next()

pub fn mailer_from_env() -> Result<DynMailer, MailError>;
```

## Environment

| Variable | Used when | Meaning |
|---|---|---|
| `MAIL_PROVIDER` | always | `smtp`, `resend` or `memory`. If unset, the error lists the providers compiled in. |
| `MAIL_FROM` | always | Sender mailbox, e.g. `App <noreply@example.org>` |
| `SMTP_URL` | `smtp` | `smtps://host:465` or `smtp://host:587`. STARTTLS is required off loopback. |
| `SMTP_USERNAME` / `SMTP_PASSWORD` | `smtp` | `SMTP_PASSWORD` also accepts `_FILE` and `_BASE64` through `mbr-config`. |
| `RESEND_API_KEY` | `resend` | Also accepts `_FILE` and `_BASE64`. |

Choosing a provider that was not compiled in is a `Config` error that names the missing feature.

## Tracing

Each send opens a span `mail.send` with the fields `mail.provider`, `mail.recipients` (a count) and `outcome`. It never records addresses, the subject or the body.
