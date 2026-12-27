# mbr-mail

Outbound email port with SMTP (lettre, rustls), Resend and in-memory adapters chosen at runtime.

```toml
[dependencies]
mbr-mail = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.4", features = ["smtp", "resend"] }

[dev-dependencies]
mbr-mail = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.4", features = ["mem"] }
```

Guide: [`docs/guides/mail.md`](../../docs/guides/mail.md).

## Purpose

One `Mailer` trait, one validated `Message`, and three adapters behind features. Services pick the provider with `MAIL_PROVIDER` at runtime, so moving from a local Mailpit to SMTP or Resend in production is a config change, not a code change.

## When not to use

- Bulk or marketing mail: a message carries at most 50 recipients and there is no queue, retry or bounce handling. Send from a job and retry when `MailError::is_retryable()`.
- Receiving or parsing mail.

## Features

| Feature | Adds |
|---|---|
| `smtp` | `SmtpMailer` over lettre with rustls. `smtps://` is implicit TLS, `smtp://` requires STARTTLS, and plaintext is allowed only to loopback. |
| `resend` | `ResendMailer`: one JSON POST to `{base_url}/emails` with a Bearer key over reqwest. |
| `mem` | `MemoryOutbox` with `sent()` and `fail_next()` for tests. |

None is on by default.

## Environment

| Variable | Meaning |
|---|---|
| `MAIL_PROVIDER` | `smtp`, `resend` or `memory` |
| `MAIL_FROM` | Sender, e.g. `App <noreply@example.org>` |
| `SMTP_URL` | `smtps://host:465` or `smtp://host:587` (no credentials in the URL) |
| `SMTP_USERNAME` / `SMTP_PASSWORD` | Set both or neither; the password also accepts `_FILE` and `_BASE64` |
| `RESEND_API_KEY` | Also accepts `_FILE` and `_BASE64` |

## Wiring example

```rust,no_run
use mbr_mail::{DynMailer, Mailbox, Mailer, Message, mailer_from_env};

async fn startup_and_send() -> mbr_mail::Result<()> {
    let mailer: DynMailer = mailer_from_env()?; // once at startup; clones share the transport
    let to: Mailbox = "Ada <ada@example.org>".parse()?;
    let message = Message::new([to], "Welcome", "Thanks for signing up.")?
        .with_html("<p>Thanks for signing up.</p>");
    mailer.send(message).await
}
```

Replies, copies and files are `with_*` calls on the message:

```rust
use mbr_mail::{Attachment, Mailbox, Message};

fn quote_request(staff: Mailbox, manager: Mailbox, visitor: Mailbox, pdf: Vec<u8>) -> mbr_mail::Result<Message> {
    Message::new([staff], "New quote request", "See the attached form.")?
        .with_reply_to(visitor)
        .with_cc([manager])?
        .with_attachment(Attachment::new("form.pdf", "application/pdf", pdf)?)
}
```

Register `mailer.clone()` with `mbr-health` as a soft check: SMTP probes with `NOOP`, Resend and memory are always `Up`.

Each send emits a `mail.send` span with `mail.provider`, `mail.recipients` (a count) and `outcome`. Addresses, the subject and the body are never recorded, and `MailError`'s `Display` never contains a password or API key.

## Testing

```rust,no_run
use mbr_mail::{DynMailer, MailError, Mailer, MemoryOutbox, Message};

async fn test_signup_sends_mail() {
    let outbox = MemoryOutbox::new();
    let mailer = DynMailer::new(outbox.clone()); // hand this to the code under test
    let message = Message::new(["a@example.test".parse().unwrap()], "Hi", "Body").unwrap();
    mailer.send(message).await.unwrap();
    assert_eq!(outbox.sent()[0].subject(), "Hi");

    outbox.fail_next(MailError::Send { retryable: true, reason: "relay down".into() });
    // the next send fails, so you can test your retry path
}
```

### Migrating from a single-recipient `Outbox`

`Message { to, subject, text }` with a `String` recipient becomes `Message::new([to.parse()?], subject, text)?`. Messages without HTML are sent as text only; nothing wraps the text in `<pre>` any more. `smtps://user:pass@host` URLs are refused: move the credentials to `SMTP_USERNAME` and `SMTP_PASSWORD`.
