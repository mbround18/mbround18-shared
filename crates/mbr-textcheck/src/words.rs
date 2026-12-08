//! Caller-supplied word lists.

use std::collections::BTreeSet;

use crate::Finding;
use crate::normalize::{fold, word_tokens};

/// A line of a word list that could not be read. Names the line (1-based),
/// never its contents, so the error is safe to log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WordListError {
    /// The line has no tab between category and term.
    #[error("word list line {line}: expected `category<TAB>term`")]
    MissingTab {
        /// The 1-based line number.
        line: usize,
    },
    /// The category is not a lowercase label matching `[a-z0-9_-]+`.
    #[error("word list line {line}: the category must match [a-z0-9_-]+")]
    InvalidCategory {
        /// The 1-based line number.
        line: usize,
    },
    /// The term has no letters once folded.
    #[error("word list line {line}: the term is empty")]
    EmptyTerm {
        /// The 1-based line number.
        line: usize,
    },
}

impl WordListError {
    /// The 1-based line number the error is on.
    #[must_use]
    pub const fn line(&self) -> usize {
        match *self {
            Self::MissingTab { line }
            | Self::InvalidCategory { line }
            | Self::EmptyTerm { line } => line,
        }
    }
}

/// A parsed word list: `category<TAB>term` lines, `#` comments.
///
/// Categories are labels the caller chooses (`[a-z0-9_-]+`); a match is
/// reported as [`Finding::Word`] with that label. A term may be several
/// words, matched as a whole-word sequence.
///
/// `Debug` shows only the number of entries and the categories, never the
/// terms.
#[derive(Clone, Default)]
pub struct WordList {
    /// Category, and the term as folded words.
    entries: Vec<(String, Vec<String>)>,
}

impl std::fmt::Debug for WordList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WordList")
            .field("len", &self.len())
            .field("categories", &self.categories())
            .finish()
    }
}

fn is_label(category: &str) -> bool {
    !category.is_empty()
        && category
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

impl WordList {
    /// Parse a list. Blank lines and lines starting with `#` are skipped.
    ///
    /// # Errors
    ///
    /// The first bad line: [`WordListError::MissingTab`],
    /// [`WordListError::InvalidCategory`] or [`WordListError::EmptyTerm`].
    pub fn parse(src: &str) -> Result<Self, WordListError> {
        let mut entries = Vec::new();
        for (index, raw) in src.lines().enumerate() {
            let line = index + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let (category, term) = raw
                .split_once('\t')
                .ok_or(WordListError::MissingTab { line })?;
            let category = category.trim();
            if !is_label(category) {
                return Err(WordListError::InvalidCategory { line });
            }
            let tokens = word_tokens(&fold(term.trim()));
            if tokens.is_empty() {
                return Err(WordListError::EmptyTerm { line });
            }
            entries.push((category.to_owned(), tokens));
        }
        Ok(Self { entries })
    }

    /// The number of entries.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the list has no entries.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The distinct categories, sorted.
    #[must_use]
    pub fn categories(&self) -> Vec<&str> {
        self.entries
            .iter()
            .map(|(category, _)| category.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Add a [`Finding::Word`] for every category with a term in `folded`.
    pub(crate) fn detect(&self, folded: &str, found: &mut BTreeSet<Finding>) {
        if self.entries.is_empty() {
            return;
        }
        let tokens = word_tokens(folded);
        for (category, term) in &self.entries {
            if tokens.windows(term.len()).any(|w| w == term.as_slice()) {
                found.insert(Finding::Word {
                    category: category.clone(),
                });
            }
        }
    }
}
