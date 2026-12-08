//! `Message` and `Mailbox` validation.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_mail::{MAX_RECIPIENTS, MailError, Mailbox, Message};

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
