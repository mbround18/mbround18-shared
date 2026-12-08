//! Checks on short member text: contact details, links, and terms from a
//! word list the caller supplies.
//!
//! [`check`] scans a comment for an email address, a phone number or a link
//! and says which of those it found. [`check_with`] also matches the terms in
//! a [`WordList`]. Neither ever says what matched: a word finding is the
//! caller's category label, so a [`Finding`] is safe to store, log or show to
//! staff.
//!
//! The crate ships no term list. Load your own with [`WordList::parse`] from
//! a reviewed file (`category<TAB>term` lines, `#` comments).
//!
//! Pure: no I/O, no async, no clock. Compiles for `wasm32-unknown-unknown`.
//!
//! What is caught:
//! - **Email**: `name@host.tld`, and spelled out (`name at host dot com`,
//!   `name (at) host (dot) com`).
//! - **Phone**: seven or more digits in one run, with spaces, dots, dashes,
//!   brackets or `+` between them, or seven or more digits written as words
//!   (`five oh three …`). A run of four-digit years (`1999-2004`) is not a
//!   phone number.
//! - **Link**: `scheme://`, `www.`, or a bare `label.tld` (or `label dot tld`)
//!   for the top-level domains in [`TLDS`].
//! - **Word**: a listed term, matched on whole words after folding look-alike
//!   letters, leetspeak and repeated letters, including spaced or dotted
//!   letters (`z o r b`, `z.o.r.b`).
//!
//! Text is folded with NFKC first, so full-width and styled letters
//! (`ｅｘａｍｐｌｅ．ｃｏｍ`, `𝐞𝐱𝐚𝐦𝐩𝐥𝐞`) are read as plain ones. Input longer
//! than [`MAX_INPUT_BYTES`] is checked on its first [`MAX_INPUT_BYTES`]
//! bytes and also reported as [`Finding::TooLong`].
//!
//! ```
//! use mbr_textcheck::{Finding, WordList, check, check_with};
//!
//! # fn main() -> Result<(), mbr_textcheck::WordListError> {
//! // Detectors only.
//! assert_eq!(check("mail me: ana at example dot com"), [Finding::Email]);
//!
//! // With your own list (a reviewed file in your repo, e.g. via include_str!).
//! let words = WordList::parse("# our list\nthreat\tzorblat\n")?;
//! let found = check_with("i will z0rbl4t you, see example.com", &words);
//! assert_eq!(found.iter().map(Finding::kind).collect::<Vec<_>>(), ["link", "word"]);
//! assert_eq!(found[1].detail(), Some("threat"));
//! # Ok(())
//! # }
//! ```
#![forbid(unsafe_code)]

mod contact;
mod normalize;
mod words;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
struct ReadmeDoctests;

use std::collections::BTreeSet;

pub use contact::TLDS;
pub use words::{WordList, WordListError};

/// The longest input checked, in bytes. Longer input is cut to this (on a
/// char boundary) and also reported as [`Finding::TooLong`].
pub const MAX_INPUT_BYTES: usize = 4096;

/// One thing a text check found. Never carries the matched text.
///
/// Variants are ordered as results are: `Email`, `Phone`, `Link`, `Word`
/// (by category), `TooLong`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Finding {
    /// An email address, plain or spelled out.
    Email,
    /// A phone number, in digits or in words.
    Phone,
    /// A link: a scheme, `www.`, or a bare domain.
    Link,
    /// A term from the caller's [`WordList`].
    Word {
        /// The caller's category label for the matched term.
        category: String,
    },
    /// The input was longer than [`MAX_INPUT_BYTES`]; only its head was
    /// checked.
    TooLong,
}

impl Finding {
    /// `email`, `phone`, `link`, `word` or `too_long`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Phone => "phone",
            Self::Link => "link",
            Self::Word { .. } => "word",
            Self::TooLong => "too_long",
        }
    }

    /// The category of a word finding; `None` for the others.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Word { category } => Some(category),
            _ => None,
        }
    }
}

/// Check `text` for email addresses, phone numbers and links. Never reports
/// [`Finding::Word`]. Each finding appears once, in a fixed order.
#[must_use]
pub fn check(text: &str) -> Vec<Finding> {
    run(text, None)
}

/// [`check`], plus the terms in `words`. Each finding appears once, in a
/// fixed order.
#[must_use]
pub fn check_with(text: &str, words: &WordList) -> Vec<Finding> {
    run(text, Some(words))
}

fn run(text: &str, words: Option<&WordList>) -> Vec<Finding> {
    let mut found = BTreeSet::new();
    let text = if text.len() > MAX_INPUT_BYTES {
        found.insert(Finding::TooLong);
        &text[..text.floor_char_boundary(MAX_INPUT_BYTES)]
    } else {
        text
    };
    let folded = normalize::fold(text);
    contact::detect(&folded, &mut found);
    if let Some(words) = words {
        words.detect(&folded, &mut found);
    }
    found.into_iter().collect()
}
