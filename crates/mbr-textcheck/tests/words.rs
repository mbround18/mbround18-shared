//! Caller-supplied word lists: parsing, caller-chosen categories, and term
//! matching through spacing, leetspeak, repeats and look-alike letters. Every
//! term is invented (see `fixtures/words.txt`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_textcheck::{Finding, WordList, WordListError, check_with};

fn list() -> WordList {
    WordList::parse(include_str!("fixtures/words.txt")).unwrap()
}

fn word(category: &str) -> [Finding; 1] {
    [Finding::Word {
        category: category.into(),
    }]
}

#[test]
fn the_fixture_parses_with_its_caller_chosen_categories() {
    let list = list();
    assert_eq!(list.len(), 3);
    assert!(!list.is_empty());
    assert_eq!(list.categories(), ["doxxing", "spicy", "threat"]);
    assert!(WordList::parse("").unwrap().is_empty());
    assert!(WordList::parse("# only a comment\n\n").unwrap().is_empty());
    assert_eq!(WordList::default().len(), 0);
}

#[test]
fn every_fixture_entry_flags_its_own_category() {
    for (category, term) in [
        ("threat", "zorblat"),
        ("doxxing", "plonk vista"),
        ("spicy", "vexnod"),
    ] {
        assert_eq!(check_with(term, &list()), word(category), "{term:?}");
    }
}

#[test]
fn words_match_folded_leet_repeated_and_spaced_variants() {
    for text in [
        "i will zorblat you",
        "I WILL ZORBLAT YOU",
        "i will z0rbl4t you",
        "i will zorbl@t you",
        "i will zooooorblaaaat you",
        "i will z o r b l a t you",
        "i will z.o.r.b.l.a.t you",
        "zorblat.",
    ] {
        assert_eq!(check_with(text, &list()), word("threat"), "{text:?}");
    }
    assert_eq!(
        check_with("what's your plonk   vista?", &list()),
        word("doxxing")
    );
    assert_eq!(check_with("send v3xn0d", &list()), word("spicy"));
    assert_eq!(check_with("send vexno$d", &list()), Vec::new());
}

#[test]
fn lookalike_letters_are_folded_before_matching() {
    for text in [
        "I will zоrblat you",        // Cyrillic о
        "I will zοrblαt you",        // Greek ο and α
        "I will ｚｏｒｂｌａｔ you", // full-width
        "I will 𝐳𝐨𝐫𝐛𝐥𝐚𝐭 you",        // mathematical bold
    ] {
        assert_eq!(check_with(text, &list()), word("threat"), "{text:?}");
    }
}

#[test]
fn whole_words_only() {
    assert_eq!(check_with("zorblatful zorblater", &list()), Vec::new());
    assert_eq!(check_with("my plonk is lovely", &list()), Vec::new());
    assert_eq!(check_with("vista plonk", &list()), Vec::new());
}

#[test]
fn a_finding_names_a_category_never_the_text() {
    let found = check_with("z0rblat", &list());
    assert_eq!(found, word("threat"));
    assert_eq!(found[0].kind(), "word");
    assert_eq!(found[0].detail(), Some("threat"));
    let shown = format!("{found:?}");
    assert!(
        !shown.contains("zorblat") && !shown.contains("z0rblat"),
        "{shown}"
    );
    assert_eq!(Finding::Email.detail(), None);
}

#[test]
fn categories_are_any_lowercase_label() {
    let list = WordList::parse("my-label_2\tzorblat\nx\tvexnod\n").unwrap();
    assert_eq!(list.categories(), ["my-label_2", "x"]);
    assert_eq!(check_with("zorblat", &list), word("my-label_2"));
}

#[test]
fn several_categories_report_in_order_once_each() {
    let found = check_with("vexnod zorblat vexnod", &list());
    assert_eq!(
        found,
        [
            Finding::Word {
                category: "spicy".into()
            },
            Finding::Word {
                category: "threat".into()
            },
        ]
    );
}

#[test]
fn a_line_without_a_tab_is_an_error_naming_the_line_not_the_term() {
    let err = WordList::parse("# header\nthreat\tzorblat\nthreat zorblat\n").unwrap_err();
    assert_eq!(err, WordListError::MissingTab { line: 3 });
    assert_eq!(err.line(), 3);
    let shown = err.to_string();
    assert!(shown.contains("line 3"), "{shown}");
    assert!(!shown.contains("zorblat"), "{shown}");
}

#[test]
fn a_bad_category_is_an_error_naming_the_line_not_the_term() {
    for (src, line) in [
        ("Threat\tzorblat", 1),
        ("\n\nthr eat\tzorblat", 3),
        ("\tzorblat", 1),
        ("thréat\tzorblat", 1),
        ("threat!\tzorblat", 1),
    ] {
        let err = WordList::parse(src).unwrap_err();
        assert_eq!(err, WordListError::InvalidCategory { line }, "{src:?}");
        let shown = err.to_string();
        assert!(shown.contains(&format!("line {line}")), "{shown}");
        assert!(!shown.contains("zorblat"), "{shown}");
    }
}

#[test]
fn an_empty_term_is_an_error() {
    for src in ["threat\t", "threat\t   ", "threat\t!!!"] {
        assert_eq!(
            WordList::parse(src).unwrap_err(),
            WordListError::EmptyTerm { line: 1 },
            "{src:?}"
        );
    }
}
