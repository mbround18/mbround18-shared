//! `MAIL_PROVIDER` selection through `mailer_from_lookup`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use mbr_mail::{MailError, mailer_from_lookup};

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn config_error(pairs: &[(&str, &str)]) -> String {
    match mailer_from_lookup(env(pairs)) {
        Err(MailError::Config(msg)) => msg,
        Err(other) => panic!("expected Config, got {other:?}"),
        Ok(m) => panic!("expected an error, got a {} mailer", m.name()),
    }
}

#[test]
fn an_unset_provider_lists_what_was_compiled_in() {
    let msg = config_error(&[("MAIL_FROM", "a@example.test")]);
    assert!(msg.contains("MAIL_PROVIDER"), "{msg}");
    #[cfg(feature = "smtp")]
    assert!(msg.contains("smtp"), "{msg}");
    #[cfg(feature = "resend")]
    assert!(msg.contains("resend"), "{msg}");
    #[cfg(feature = "mem")]
    assert!(msg.contains("memory"), "{msg}");
}

#[test]
fn an_unknown_provider_is_a_config_error() {
    let msg = config_error(&[
        ("MAIL_PROVIDER", "carrier-pigeon"),
        ("MAIL_FROM", "a@example.test"),
    ]);
    assert!(msg.contains("carrier-pigeon"), "{msg}");
    assert!(msg.contains("MAIL_PROVIDER"), "{msg}");
}

#[cfg(feature = "mem")]
#[test]
fn memory_is_selected_case_insensitively() {
    let m = mailer_from_lookup(env(&[
        ("MAIL_PROVIDER", " Memory "),
        ("MAIL_FROM", "a@example.test"),
    ]))
    .expect("memory mailer");
    assert_eq!(m.name(), "memory");
}

#[cfg(feature = "mem")]
#[test]
fn mail_from_is_required_and_must_parse() {
    let msg = config_error(&[("MAIL_PROVIDER", "memory")]);
    assert!(msg.contains("MAIL_FROM"), "{msg}");
    let err =
        mailer_from_lookup(env(&[("MAIL_PROVIDER", "memory"), ("MAIL_FROM", "nope")])).unwrap_err();
    assert!(matches!(err, MailError::Address(_)), "{err:?}");
}

#[cfg(feature = "smtp")]
#[test]
fn smtp_is_built_from_env_without_connecting() {
    let m = mailer_from_lookup(env(&[
        ("MAIL_PROVIDER", "smtp"),
        ("MAIL_FROM", "App <no-reply@example.test>"),
        ("SMTP_URL", "smtp://mail.example.test:587"),
        ("SMTP_USERNAME", "app"),
        ("SMTP_PASSWORD", "hunter2-smtp"),
    ]))
    .expect("smtp mailer");
    assert_eq!(m.name(), "smtp");
}

#[cfg(feature = "smtp")]
#[test]
fn smtp_needs_a_url_and_paired_credentials() {
    let msg = config_error(&[("MAIL_PROVIDER", "smtp"), ("MAIL_FROM", "a@example.test")]);
    assert!(msg.contains("SMTP_URL"), "{msg}");

    let msg = config_error(&[
        ("MAIL_PROVIDER", "smtp"),
        ("MAIL_FROM", "a@example.test"),
        ("SMTP_URL", "smtp://localhost:1025"),
        ("SMTP_PASSWORD", "hunter2-smtp"),
    ]);
    assert!(msg.contains("SMTP_USERNAME"), "{msg}");
    assert!(!msg.contains("hunter2"), "{msg}");
}

#[cfg(feature = "smtp")]
#[test]
fn smtp_password_can_come_from_base64() {
    // "hunter2-smtp" in standard base64.
    let m = mailer_from_lookup(env(&[
        ("MAIL_PROVIDER", "smtp"),
        ("MAIL_FROM", "a@example.test"),
        ("SMTP_URL", "smtps://mail.example.test"),
        ("SMTP_USERNAME", "app"),
        ("SMTP_PASSWORD_BASE64", "aHVudGVyMi1zbXRw"),
    ]))
    .expect("smtp mailer");
    assert_eq!(m.name(), "smtp");
}

#[cfg(feature = "resend")]
#[test]
fn resend_is_built_from_env() {
    let m = mailer_from_lookup(env(&[
        ("MAIL_PROVIDER", "resend"),
        ("MAIL_FROM", "a@example.test"),
        ("RESEND_API_KEY", "re_test_secret"),
    ]))
    .expect("resend mailer");
    assert_eq!(m.name(), "resend");
}

#[cfg(feature = "resend")]
#[test]
fn resend_needs_a_key() {
    let msg = config_error(&[("MAIL_PROVIDER", "resend"), ("MAIL_FROM", "a@example.test")]);
    assert!(msg.contains("RESEND_API_KEY"), "{msg}");
}

#[cfg(not(feature = "smtp"))]
#[test]
fn smtp_without_the_feature_names_the_feature() {
    let msg = config_error(&[("MAIL_PROVIDER", "smtp"), ("MAIL_FROM", "a@example.test")]);
    assert!(msg.contains("`smtp` feature"), "{msg}");
}

#[cfg(not(feature = "resend"))]
#[test]
fn resend_without_the_feature_names_the_feature() {
    let msg = config_error(&[("MAIL_PROVIDER", "resend"), ("MAIL_FROM", "a@example.test")]);
    assert!(msg.contains("`resend` feature"), "{msg}");
}

#[cfg(not(feature = "mem"))]
#[test]
fn memory_without_the_feature_names_the_feature() {
    let msg = config_error(&[("MAIL_PROVIDER", "memory"), ("MAIL_FROM", "a@example.test")]);
    assert!(msg.contains("`mem` feature"), "{msg}");
}
