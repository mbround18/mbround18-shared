## Purpose
Checks short member text. `check(text)` runs the email, phone and link detectors; `check_with(text, &words)` also matches the terms of a caller-supplied `WordList`. Both return `Vec<Finding>`, deduplicated and ordered: `Email`, `Phone`, `Link`, `Word { category }`, `TooLong`. A finding never holds the matched text; `kind()` gives `email|phone|link|word|too_long` and `detail()` gives the category label of a word finding. `WordList::parse(src)` reads `category<TAB>term` lines with `#` comments; categories are caller-chosen labels matching `[a-z0-9_-]+`, and a bad line is a `WordListError` carrying only its line number. Input over `MAX_INPUT_BYTES` (4096) is checked on its head and also reported as `TooLong`. Pure, no I/O, compiles for `wasm32-unknown-unknown`.

## When not to use
- Do not expect a term list from this crate; it ships none. Keep yours in your repo as a reviewed file.
- Do not use it on long documents; it is tuned for comments and bios and stops at 4 KiB.
- Do not use a finding as proof of intent. It is a signal to hold a post for review or ask the author to rephrase, not an automatic ban.
- Do not log the input next to the findings; the point is that findings alone are safe to keep.

## Features
None. Dependencies are `regex`, `unicode-normalization` and `thiserror`.

## Environment
None. The word list is whatever string you pass to `WordList::parse`.

## Wiring example
```rust
use std::sync::LazyLock;
use mbr_textcheck::{Finding, WordList, check_with};

// In your app: include_str!("../moderation/words.txt"), a reviewed file.
const WORDS_SRC: &str = "# category<TAB>term\nthreat\tzorblat\ndoxxing\tplonk vista\n";

static WORDS: LazyLock<WordList> = LazyLock::new(|| {
    // A bad line fails loudly at startup with its line number only.
    WordList::parse(WORDS_SRC).unwrap_or_else(|e| panic!("word list: {e}"))
});

/// Hold a comment for review when anything is found; store kinds, not text.
fn moderate(comment: &str) -> Result<(), Vec<String>> {
    let found = check_with(comment, &WORDS);
    if found.is_empty() {
        return Ok(());
    }
    Err(found
        .iter()
        .map(|f| match f.detail() {
            Some(category) => format!("{}:{category}", f.kind()),
            None => f.kind().to_owned(),
        })
        .collect())
}

fn main() {
    assert_eq!(moderate("great set tonight"), Ok(()));
    assert_eq!(
        moderate("what's your plonk vista? mail ana at example dot com"),
        Err(vec!["email".to_owned(), "word:doxxing".to_owned()])
    );
    assert!(matches!(check_with("x", &WORDS).as_slice(), [] | [Finding::TooLong]));
}
```

## Test adapter
None needed: `check` and `check_with` are pure functions. Build a `WordList` from a test-only string with `WordList::parse`, using invented terms.
