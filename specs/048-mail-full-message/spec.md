# Feature Specification: Full email messages

**Feature Branch**: `048-mail-full-message` | **Created**: 2026-12-27 | **Status**: Draft

**Input**: ace-auto emails staff about a form a visitor filled in, and Reply writes to the no-reply sender instead of the visitor (`mail-reply-to`). The owner approved that and asked for Cc, Bcc and full email support in the same change.

## User stories

1. **P1.** Staff press Reply on a form alert and write to the visitor.
2. **P1.** I copy someone openly (Cc) or without the others seeing (Bcc).
3. **P2.** I attach a PDF or a calendar file, and show a logo inside the HTML.
4. **P2.** Follow-up emails land in the same conversation as the first.
5. **P3.** I set another header, such as `List-Unsubscribe`, or send from a second address of mine.

## Requirements

- **FR-001** `Message` gains: `with_reply_to`, `with_cc`, `with_bcc`, `with_from`, `with_attachment`, `with_in_reply_to`, `with_references` and `with_header`, each with a getter. A message that uses none of them is sent exactly as before.
- **FR-002** A message's own Reply-To or From wins over the adapter's.
- **FR-003** Bcc addresses receive the message and appear in no header.
- **FR-004** The cap of 50 counts To, Cc and Bcc together, and so does the `mail.recipients` count.
- **FR-005** `Attachment` holds a file name, a content type and bytes; `Attachment::inline` shows it inside the HTML through `cid:`. Attachments total at most 25 MiB, which stays under Resend's 40 MB after encoding.
- **FR-006** Nothing with a line break or control character can reach a header. `with_header` refuses headers the crate or the relay sets, and repeats.
- **FR-007** SMTP, Resend and `MemoryOutbox` all carry every field. Addresses, headers, file names and contents are never logged, and an attachment's `Debug` shows only its size.

## Success criteria

- **SC-001** Tests over the fake SMTP server and the mock Resend API see each field when set and none when not.

## Limits

- Not included: DKIM signing and S/MIME (the relay's job), choosing the Message-ID (the relay's job), scheduling and tags (Resend only), bulk mail.
