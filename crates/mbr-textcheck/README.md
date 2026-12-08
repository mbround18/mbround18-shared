# mbr-textcheck

Scan short member text (comments, bios, display names) for email addresses, phone numbers, links and the terms in your own word list. It reports categories, never the matched text, so a result is safe to store, log or show to staff.

```toml
[dependencies]
mbr-textcheck = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.2.0" }
```

Guide: [`docs/guides/textcheck.md`](../../docs/guides/textcheck.md).

## Usage

```rust
use mbr_textcheck::{Finding, WordList, check, check_with};

fn main() -> Result<(), mbr_textcheck::WordListError> {
    // Built-in detectors only.
    assert_eq!(check("call me on 503 555 0199"), [Finding::Phone]);

    // Your own list: category<TAB>term per line, # comments.
    let words = WordList::parse("# reviewed 2026-12-01\nthreat\tzorblat\n")?;
    let found = check_with("i will z o r b l a t you", &words);
    assert_eq!(found, [Finding::Word { category: "threat".into() }]);
    Ok(())
}
```

- **No term list ships.** `check` never reports `Word`; bring a list and call `check_with`.
- Categories are your own lowercase labels (`[a-z0-9_-]+`). A parse error names the line number, never the term.
- Text is folded before matching: NFKC, lower case, Cyrillic and Greek look-alikes, leetspeak (`0 1 3 4 5 @ $`), repeated letters, and spaced or dotted single letters. Terms match whole words only.
- Results are deduplicated and ordered `email`, `phone`, `link`, `word` (by category), `too_long`.
- Input over 4096 bytes is checked on its first 4096 (cut on a char boundary) and also reported as `Finding::TooLong`.
- Pure and synchronous; compiles for `wasm32-unknown-unknown`, so the browser can run the same check before submit.
