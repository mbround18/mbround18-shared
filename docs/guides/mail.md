# Sending mail

Every mbround18 service that sends email does it through `mbr-mail`, so switching from a
local Mailpit to an SMTP relay or Resend is a configuration change. This guide is for
operators and service authors; crate wiring is in
[`crates/mbr-mail/llms.md`](../../crates/mbr-mail/llms.md).

## Choosing a provider

Set `MAIL_PROVIDER` and `MAIL_FROM`, then the variables for that provider:

| `MAIL_PROVIDER` | Cargo feature | Also set | Typical use |
|---|---|---|---|
| `smtp` | `smtp` | `SMTP_URL`, optionally `SMTP_USERNAME` and `SMTP_PASSWORD` | Mailpit locally, a relay in production |
| `resend` | `resend` | `RESEND_API_KEY` | Production through the Resend API |
| `memory` | `mem` | nothing | Tests and demos: nothing is delivered |

`MAIL_FROM` is a mailbox such as `App <noreply@example.org>`. The value is matched without
regard to case. If `MAIL_PROVIDER` is unset or unknown, startup fails with a message listing
the providers compiled into the binary. If it names a provider whose feature was not
compiled in, the message names the feature to enable.

Secrets (`SMTP_URL`, `SMTP_PASSWORD`, `RESEND_API_KEY`) can also be given as `NAME_FILE`
(a mounted Kubernetes Secret) or `NAME_BASE64`, through `mbr-config`.

## SMTP and TLS

| `SMTP_URL` | Connection | Default port |
|---|---|---|
| `smtps://mail.example.org` | TLS from the first byte | 465 |
| `smtp://mail.example.org` | STARTTLS, required: no mail moves if the relay does not offer it | 587 |
| `smtp://localhost:1025` (or `127.0.0.1`, `[::1]`) | Plaintext, for a local Mailpit or a sidecar relay | 587 |
| `smtp://localhost:1025?tls=required` | STARTTLS required on loopback too | 587 |

There is no way to send plaintext to a remote host. Credentials in the URL
(`smtps://user:pass@host`) are refused at startup so they cannot leak into logs: use
`SMTP_USERNAME` and `SMTP_PASSWORD`, and set both or neither. Every command has a 10 s
timeout.

Local development with Mailpit:

```sh
MAIL_PROVIDER=smtp
MAIL_FROM="Dev <dev@example.test>"
SMTP_URL=smtp://localhost:1025
```

## Resend

`RESEND_API_KEY` is sent as a Bearer token in one JSON POST to
`https://api.resend.com/emails` per message, with a 10 s timeout. Messages without an HTML
body are sent as text only.

## Messages

A message has 1 to 50 recipients, a subject without line breaks, a text body and an optional
HTML alternative. Anything else is rejected before it reaches the provider. The 50-recipient
cap is deliberate: this is transactional mail, not a bulk sender.

## Failures and retries

`MailError::Send` carries `retryable`:

| Cause | Retryable |
|---|---|
| SMTP 4xx, connection failure, timeout | yes |
| SMTP 5xx, TLS failure, relay without required STARTTLS | no |
| Resend HTTP 429 or 5xx, connection failure, timeout | yes |
| Resend other 4xx (bad key, validation) | no |

The crate does not retry. Send from a background job (NATS JetStream) and redeliver when
`is_retryable()` is true. Error messages contain the status code and, for Resend, the error
name, never a password, API key, address, subject or body.

## Health

Register the mailer with `mbr-health` as a **soft** check named `mail`, so a mail outage shows
up in `/readyz` without taking pods out of rotation:

- SMTP connects and sends `NOOP`; it reports `down` with `smtp: unreachable` when that fails.
- Resend and memory always report `up` (Resend has no free probe endpoint).

## Telemetry

Each send emits a `mail.send` span with:

| Field | Value |
|---|---|
| `mail.provider` | `smtp`, `resend` or `memory` |
| `mail.recipients` | number of recipients |
| `outcome` | `sent`, `retryable` or `failed` |

Addresses, the subject and the body are never recorded.
