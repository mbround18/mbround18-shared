//! `Message` and `Mailbox` validation.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_mail::{Attachment, MAX_ATTACHMENT_BYTES, MAX_RECIPIENTS, MailError, Mailbox, Message};

fn mb(s: &str) -> Mailbox {
    s.parse().expect("valid mailbox")
}

#[test]
fn a_message_needs_at_least_one_recipient() {
    let err = Message::new(Vec::new(), "Hi", "Body").unwrap_err();
    assert!(matches!(err, MailError::Address(_)), "{err:?}");
}

#[test]
fn fifty_recipients_are_accepted_and_fifty_one_are_not() {
    let fifty: Vec<_> = (0..MAX_RECIPIENTS)
        .map(|i| mb(&format!("user{i}@example.test")))
        .collect();
    assert_eq!(MAX_RECIPIENTS, 50);
    let ok = Message::new(fifty.clone(), "Hi", "Body").expect("50 is the cap");
    assert_eq!(ok.to().len(), 50);

    let mut many = fifty;
    many.push(mb("one-more@example.test"));
    let err = Message::new(many, "Hi", "Body").unwrap_err();
    assert!(matches!(err, MailError::Address(_)), "{err:?}");
}

#[test]
fn a_subject_with_a_line_break_is_rejected() {
    for subject in ["Hi\r\nBcc: victim@example.test", "Hi\nthere", "Hi\rthere"] {
        let err = Message::new([mb("a@example.test")], subject, "Body").unwrap_err();
        assert!(matches!(err, MailError::Invalid(_)), "{err:?}");
        assert!(!err.to_string().contains("victim"), "{err}");
    }
}

#[test]
fn html_is_optional() {
    let m = Message::new([mb("a@example.test")], "Hi", "Body").unwrap();
    assert_eq!(m.html(), None);
    assert_eq!(m.text(), "Body");
    assert_eq!(m.subject(), "Hi");
    let m = m.with_html("<p>Body</p>");
    assert_eq!(m.html(), Some("<p>Body</p>"));
}

#[test]
fn mailboxes_parse_with_and_without_a_display_name() {
    let plain = mb("no-reply@example.test");
    assert_eq!(plain.email(), "no-reply@example.test");
    assert_eq!(plain.name(), None);
    assert_eq!(plain.to_string(), "no-reply@example.test");

    let named = mb("App <no-reply@example.test>");
    assert_eq!(named.name(), Some("App"));
    assert_eq!(named.email(), "no-reply@example.test");
    assert_eq!(named.to_string(), "App <no-reply@example.test>");

    let quoted = mb("\"Doe, Jane\" <jane@example.test>");
    assert_eq!(quoted.name(), Some("Doe, Jane"));
    assert_eq!(quoted.to_string(), "\"Doe, Jane\" <jane@example.test>");
}

#[test]
fn bad_mailboxes_are_address_errors_that_do_not_echo_the_input() {
    for bad in [
        "",
        "not an address",
        "no-at-sign",
        "@example.test",
        "user@",
        "a@b@example.test",
        "user@exa mple.test",
        "user@example..test",
        "Name <user@example.test",
        "Evil\r\n <user@example.test>",
        "user@example.test\r\nBcc: x@y.test",
    ] {
        let err = bad.parse::<Mailbox>().unwrap_err();
        assert!(matches!(err, MailError::Address(_)), "{bad:?}: {err:?}");
        if !bad.is_empty() {
            assert!(!err.to_string().contains(bad), "{err}");
        }
    }
}

fn plain() -> Message {
    Message::new([mb("a@example.test")], "Hi", "Body").unwrap()
}

#[test]
fn the_cap_counts_every_kind_of_recipient() {
    let many = |n: usize| (0..n).map(|i| mb(&format!("u{i}@example.test")));
    let m = plain()
        .with_cc(many(24))
        .unwrap()
        .with_bcc(many(25))
        .unwrap();
    assert_eq!(m.recipient_count(), MAX_RECIPIENTS);
    assert!(matches!(
        m.clone().with_cc(many(1)),
        Err(MailError::Address(_))
    ));
    assert!(matches!(m.with_bcc(many(1)), Err(MailError::Address(_))));
}

#[test]
fn headers_that_could_forge_or_repeat_are_refused() {
    let refused = |name: &str, value: &str| {
        let err = plain().with_header(name, value).unwrap_err();
        assert!(matches!(err, MailError::Invalid(_)), "{name}: {err:?}");
        assert!(!err.to_string().contains("victim"), "{err}");
    };
    for name in [
        "Bcc",
        "bcc",
        "FROM",
        "Reply-To",
        "Message-ID",
        "Content-Type",
        "Resent-To",
        "DKIM-Signature",
        "X Y",
        "X:",
        "",
        "X-\r\nBcc",
    ] {
        refused(name, "victim@example.test");
    }
    for value in ["", " ", "a\r\nBcc: victim@example.test", "a\nb", "a\0b"] {
        refused("X-Test", value);
    }
    let once = plain().with_header("X-Test", "1").unwrap();
    assert!(once.with_header("x-test", "2").is_err());
}

#[test]
fn threading_takes_only_message_ids() {
    let m = plain()
        .with_in_reply_to("<2@example.test>")
        .unwrap()
        .with_references(["<1@example.test>", "<2@example.test>"])
        .unwrap();
    assert_eq!(m.in_reply_to(), Some("<2@example.test>"));
    assert_eq!(m.references().len(), 2);
    for bad in [
        "",
        "1@example.test",
        "<1>",
        "<@x>",
        "<a@b@c>",
        "<a b@c>",
        "<a@b>\r\nX: y",
    ] {
        assert!(plain().with_in_reply_to(bad).is_err(), "{bad:?}");
        assert!(plain().with_references([bad]).is_err(), "{bad:?}");
    }
}

#[test]
fn attachments_are_checked_and_debug_shows_only_their_size() {
    let file = |name: &str, kind: &str| Attachment::new(name, kind, b"secret".to_vec());
    for (name, kind) in [
        ("", "text/plain"),
        ("../x", "text/plain"),
        ("a\r\nb", "text/plain"),
        ("a\"b", "text/plain"),
        ("a", "text"),
        ("a", "multipart/mixed"),
        ("a", "Message/rfc822"),
        ("a", "text/plain\r\nX: y"),
        ("a", "text/plain; charset"),
    ] {
        assert!(
            matches!(file(name, kind), Err(MailError::Invalid(_))),
            "{name:?} {kind:?}"
        );
    }
    let invite = file(
        "invite.ics",
        "text/calendar; method=REQUEST; charset=\"utf-8\"",
    )
    .unwrap();
    let shown = format!("{invite:?}");
    assert!(shown.contains('6') && !shown.contains("invite"), "{shown}");

    for bad in ["", "a b", "<a>", "a\r\nb"] {
        assert!(invite.clone().inline(bad).is_err(), "{bad:?}");
    }
    let logo = invite.inline("logo").unwrap();
    let m = plain().with_attachment(logo.clone()).unwrap();
    assert!(m.with_attachment(logo).is_err(), "one content id, one file");
}

#[test]
fn attachments_are_capped_one_by_one_and_together() {
    let kind = "application/octet-stream";
    assert!(Attachment::new("a", kind, vec![0; MAX_ATTACHMENT_BYTES + 1]).is_err());
    let full = Attachment::new("a", kind, vec![0; MAX_ATTACHMENT_BYTES]).unwrap();
    let m = plain().with_attachment(full).unwrap();
    let one = Attachment::new("b", kind, vec![0]).unwrap();
    assert!(matches!(m.with_attachment(one), Err(MailError::Invalid(_))));
}
