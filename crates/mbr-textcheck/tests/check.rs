//! The built-in detectors (email, phone, link), the input cap, and the
//! promise that a finding never carries the text it matched.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_textcheck::{Finding, MAX_INPUT_BYTES, WordList, check, check_with};

fn list() -> WordList {
    WordList::parse(include_str!("fixtures/words.txt")).unwrap()
}

fn kinds(text: &str) -> Vec<&'static str> {
    check_with(text, &list())
        .iter()
        .map(Finding::kind)
        .collect()
}

#[test]
fn a_clean_comment_passes() {
    for text in [
        "Great set! That drop at 2:30 was unreal.",
        "See you at the show tonight.",
        "Saw them in 1999-2004 and again in 2019.",
        "Track 3 of 12, 4 minutes in. 10/10",
        "Best night ever 🔥🔥🔥",
        "mr. smith played the encore. so good",
    ] {
        assert_eq!(check_with(text, &list()), Vec::new(), "{text:?}");
        assert_eq!(check(text), Vec::new(), "{text:?}");
    }
}

#[test]
fn emails_are_caught_plain_and_spelled_out() {
    for text in [
        "write me: ana.lopez@gmail.com",
        "ana @ gmail.com",
        "ana at gmail dot com",
        "ANA AT GMAIL DOT COM",
        "ana (at) gmail (dot) com",
        "ana[at]gmail[dot]com",
    ] {
        assert_eq!(kinds(text), ["email"], "{text:?}");
    }
}

#[test]
fn phones_are_caught_spaced_dotted_and_in_words() {
    for text in [
        "call me 503 555 0199",
        "503.555.0199",
        "(503) 555-0199",
        "+1 503-555-0199",
        "5 0 3 5 5 5 0 1 9 9",
        "five oh three five five five oh one nine nine",
        "text 5035550199 later",
    ] {
        assert_eq!(kinds(text), ["phone"], "{text:?}");
    }
}

#[test]
fn a_year_range_is_not_a_phone() {
    for text in [
        "1999-2004",
        "toured 1999 - 2004",
        "2019–2024",
        "1999-2004-2010",
    ] {
        assert!(!kinds(text).contains(&"phone"), "{text:?}");
    }
    // Six digits is a score, not a number.
    assert!(!kinds("final 503 555").contains(&"phone"));
}

#[test]
fn links_are_caught_with_a_scheme_www_bare_or_in_words() {
    for text in [
        "https://example.org/x",
        "go to www.example.net",
        "example.com",
        "my site is band-fan.io now",
        "example dot com",
        "example (dot) tv",
    ] {
        assert_eq!(kinds(text), ["link"], "{text:?}");
    }
}

#[test]
fn an_email_is_not_also_a_link() {
    assert_eq!(kinds("ana@example.com"), ["email"]);
    assert_eq!(kinds("ana@example.com or example.net"), ["email", "link"]);
}

#[test]
fn lookalike_letters_are_folded_first() {
    // Full-width letters and dot.
    assert_eq!(kinds("ｅｘａｍｐｌｅ．ｃｏｍ"), ["link"]);
    // Mathematical bold letters.
    assert_eq!(kinds("𝐞𝐱𝐚𝐦𝐩𝐥𝐞.com"), ["link"]);
    // Cyrillic а, е, о, р standing in for Latin ones.
    assert_eq!(kinds("ехаmрlе.cоm"), ["link"]);
    // Full-width digits.
    assert_eq!(kinds("５０３５５５０１９９"), ["phone"]);
}

#[test]
fn each_finding_appears_once_in_a_fixed_order() {
    let text = "zorblat zorblat ana@x.com bo@y.com 503 555 0199 999 555 1234 example.org";
    assert_eq!(kinds(text), ["email", "phone", "link", "word"]);
}

#[test]
fn check_runs_the_detectors_and_never_reports_a_word() {
    assert_eq!(check("ana at gmail dot com"), [Finding::Email]);
    for text in [
        "zorblat",
        "plonk vista",
        "vexnod",
        "z0rbl4t ana@x.com",
        "anything at all",
    ] {
        assert!(!check(text).iter().any(|f| f.kind() == "word"), "{text:?}");
    }
}

#[test]
fn kinds_and_details_are_stable() {
    assert_eq!(Finding::Email.kind(), "email");
    assert_eq!(Finding::Phone.kind(), "phone");
    assert_eq!(Finding::Link.kind(), "link");
    assert_eq!(Finding::TooLong.kind(), "too_long");
    let word = Finding::Word {
        category: "threat".into(),
    };
    assert_eq!(word.kind(), "word");
    assert_eq!(word.detail(), Some("threat"));
    for f in [
        Finding::Email,
        Finding::Phone,
        Finding::Link,
        Finding::TooLong,
    ] {
        assert_eq!(f.detail(), None);
    }
}

#[test]
fn no_finding_contains_the_input_text() {
    for text in [
        "ana.lopez@gmail.com",
        "503.555.0199",
        "https://example.org/secret-path",
        "z0rbl4t",
        "what is your plonk vista",
        "send v3xnod",
    ] {
        let found = check_with(text, &list());
        assert!(!found.is_empty(), "{text:?}");
        let shown = format!("{found:?}");
        for piece in text.split(|c: char| !c.is_alphanumeric()) {
            if piece.len() > 3 {
                assert!(
                    !shown.to_lowercase().contains(piece),
                    "{piece:?} in {shown}"
                );
            }
        }
        for f in &found {
            if let Some(detail) = f.detail() {
                assert!(!text.contains(detail), "{detail:?}");
            }
        }
    }
}

#[test]
fn input_at_the_cap_is_not_too_long() {
    let text = "a".repeat(MAX_INPUT_BYTES);
    assert_eq!(check(&text), Vec::new());
}

#[test]
fn input_over_the_cap_is_checked_on_its_head_and_flagged_too_long() {
    assert_eq!(MAX_INPUT_BYTES, 4096);
    let head = format!("ana@example.com {}", "a ".repeat(3000));
    assert!(head.len() > MAX_INPUT_BYTES);
    assert_eq!(check(&head), [Finding::Email, Finding::TooLong]);

    // Something only past the cap is not seen.
    let tail = format!("{} ana@example.com", "b".repeat(MAX_INPUT_BYTES));
    assert_eq!(check(&tail), [Finding::TooLong]);
    let tail = format!("{} zorblat", "b ".repeat(MAX_INPUT_BYTES / 2));
    assert_eq!(check_with(&tail, &list()), [Finding::TooLong]);
}

#[test]
fn the_cap_cuts_on_a_char_boundary() {
    // Three-byte characters: 4096 is not a boundary, so the cut steps back.
    let text = "€".repeat(MAX_INPUT_BYTES / 3 + 1);
    assert!(text.len() > MAX_INPUT_BYTES);
    assert_eq!(check(&text), [Finding::TooLong]);
    // Four-byte characters, with a word list.
    let text = "🔥".repeat(MAX_INPUT_BYTES / 4 + 1);
    assert_eq!(check_with(&text, &list()), [Finding::TooLong]);
}
