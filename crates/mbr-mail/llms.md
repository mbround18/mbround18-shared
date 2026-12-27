## Purpose
Outbound email port with SMTP, Resend and in-memory adapters chosen at runtime. `Mailer::send(Message)` delivers one `Message` (1 to 50 `Mailbox` recipients, a subject without CR/LF, a text body, an optional HTML alternative); the sender is adapter config. Optional: `with_reply_to(Mailbox)` (wins over the adapter's), `with_from(Mailbox)`, `with_cc`/`with_bcc` (the 50 cap covers To, Cc and Bcc together), `with_attachment(Attachment::new(filename, content_type, bytes)?)` (25 MiB in total; `.inline(content_id)?` for `cid:` images), `with_in_reply_to`/`with_references` (Message-IDs) and `with_header(name, value)` for anything else; all but the first two return `Result`. A visitor's address belongs in `with_reply_to`, never `with_from`. `mailer_from_env()` reads `MAIL_PROVIDER` and returns a cloneable `DynMailer` that also implements `mbr_health::HealthCheck` (named `mail`). `MailError` is `Config`, `Address`, `Invalid` or `Send { retryable, reason }`; its `Display` never carries a password, an API key, a body or a server reply. Every send runs in a `mail.send` span with `mail.provider`, `mail.recipients` (a count) and `outcome` (`sent`, `retryable`, `failed`), never addresses, subject or body.

## When not to use
- Do not use it for bulk or marketing mail; a message is capped at 50 recipients and there is no queue, retry or bounce handling. Put sends behind a job queue (NATS JetStream) and retry when `MailError::is_retryable()`.
- Do not use it to receive or parse mail.
- Do not put credentials in `SMTP_URL`; they are refused. Use `SMTP_USERNAME` and `SMTP_PASSWORD`.
- Do not use plain `smtp://` to a remote relay expecting plaintext; off loopback, `smtp://` always requires STARTTLS.

## Features
- `smtp`: `SmtpMailer`/`SmtpConfig`/`SmtpSecurity` over lettre with rustls (ring). `smtps://` is implicit TLS (port 465), `smtp://` is STARTTLS required (port 587), and plaintext only to `localhost`, `127.0.0.0/8` or `::1` (add `?tls=required` to force STARTTLS there too). The password is a `SecretString`. Health check: connect and `NOOP`.
- `resend`: `ResendMailer`/`ResendConfig` POSTing JSON to `{base_url}/emails` (default `https://api.resend.com`) with a Bearer key, over reqwest with rustls (ring). HTTP 429 and 5xx are retryable. Health check is config only.
- `mem`: `MemoryOutbox` with `sent()` and `fail_next(MailError)`, for tests and local development.

No feature is on by default; with none, the crate is only the port and `mailer_from_env` reports which feature to enable.

## Environment
| Variable | Used by | Meaning |
|---|---|---|
| `MAIL_PROVIDER` | all | `smtp`, `resend` or `memory` (any case). Unset or unknown is a `Config` error listing the compiled-in providers; a provider whose feature is off is a `Config` error naming the feature |
| `MAIL_FROM` | all | Sender mailbox, e.g. `App <noreply@example.org>` |
| `SMTP_URL` | `smtp` | `smtps://host[:465]` or `smtp://host[:587]`; also `_FILE` / `_BASE64` |
| `SMTP_USERNAME` / `SMTP_PASSWORD` | `smtp` | Optional, but set both or neither; the password also accepts `_FILE` / `_BASE64` |
| `RESEND_API_KEY` | `resend` | API key; also `_FILE` / `_BASE64` |

## Wiring example
```rust,no_run
use mbr_mail::{DynMailer, Mailbox, Mailer, Message, mailer_from_env};

// At startup: build once, keep it in your app state, clone it into handlers.
fn build() -> mbr_mail::Result<DynMailer> {
    let mailer = mailer_from_env()?; // MAIL_PROVIDER, MAIL_FROM, SMTP_* or RESEND_API_KEY
    // health.register_soft(mailer.clone()); // mbr-health: `mail` check
    Ok(mailer)
}

async fn welcome(mailer: &DynMailer, user: &str) -> mbr_mail::Result<()> {
    let to: Mailbox = user.parse()?; // "Name <a@b>" or "a@b"
    let message = Message::new([to], "Welcome", "Thanks for signing up.")?
        .with_html("<p>Thanks for signing up.</p>");
    match mailer.send(message).await {
        Err(e) if e.is_retryable() => Err(e), // let the job queue retry it
        other => other,
    }
}
```

## Test adapter
`MemoryOutbox::new()` (feature `mem`) delivers nothing and keeps each sent `Message` in order; clones share one outbox, so hand `DynMailer::new(outbox.clone())` to the code under test and read `outbox.sent()` afterwards. `outbox.fail_next(MailError::Send { retryable: true, reason: "down".into() })` makes the next send fail (calls queue, one failure per send; failed sends are not recorded). Selecting it through `MAIL_PROVIDER=memory` logs a warning because nothing is delivered. For `ResendMailer`, point `ResendConfig::base_url` at a wiremock server; `http://` is accepted only to loopback.
