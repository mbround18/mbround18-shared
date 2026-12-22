//! Modifier keywords, and how a run of letters such as `xcs` splits into them.

use crate::Dialect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keyword {
    KeepHighest,
    KeepLowest,
    DropHighest,
    DropLowest,
    Reroll,
    RerollRecursive,
    Explode,
    ExplodePenetrating,
    ExplodeCompounding,
    ExplodeOnce,
    Implode,
    Min,
    Max,
    CountSuccesses,
    ExtraSuccess,
    CountFailures,
    SubtractFailures,
    Even,
    Odd,
    Margin,
}

/// Longest first, so that a tie between two ways to split goes to the longer first keyword.
const KEYWORDS: [(&str, Keyword); 25] = [
    ("even", Keyword::Even),
    ("odd", Keyword::Odd),
    ("min", Keyword::Min),
    ("max", Keyword::Max),
    ("kh", Keyword::KeepHighest),
    ("kl", Keyword::KeepLowest),
    ("dh", Keyword::DropHighest),
    ("dl", Keyword::DropLowest),
    ("rr", Keyword::RerollRecursive),
    ("xo", Keyword::ExplodeOnce),
    ("xp", Keyword::ExplodePenetrating),
    ("xs", Keyword::ExplodeCompounding),
    ("ds", Keyword::ExtraSuccess),
    ("cs", Keyword::CountSuccesses),
    ("cf", Keyword::CountFailures),
    ("df", Keyword::CountFailures),
    ("sf", Keyword::SubtractFailures),
    ("eo", Keyword::Even),
    ("od", Keyword::Odd),
    ("ms", Keyword::Margin),
    ("k", Keyword::KeepHighest),
    ("d", Keyword::DropLowest),
    ("r", Keyword::Reroll),
    ("x", Keyword::Explode),
    ("i", Keyword::Implode),
];

/// The keywords `thunderforge-dice` had.
const OLDER: [&str; 16] = [
    "min", "max", "kh", "kl", "dh", "dl", "rr", "xo", "cs", "cf", "sf", "eo", "od", "ms", "r", "x",
];

/// How many keywords the rest of a word takes, and the first of them with its length.
type Split = (usize, Option<(Keyword, usize)>);

/// Splits `word` into the fewest keywords, or `None` when it isn't made only of keywords.
/// Each comes with the length of its text.
///
/// In the `ThunderForge` dialect a word made only of older keywords splits into those, so `xod`
/// is `x` and `od`.
pub(crate) fn split(word: &str, dialect: Dialect) -> Option<Vec<(Keyword, usize)>> {
    let word = word.to_ascii_lowercase();
    let older = match dialect {
        Dialect::Standard => None,
        Dialect::ThunderForge => split_into(&word, |text| OLDER.contains(&text)),
    };
    older.or_else(|| split_into(&word, |_| true))
}

fn split_into(word: &str, allowed: impl Fn(&str) -> bool) -> Option<Vec<(Keyword, usize)>> {
    // `best[i]` is the shortest split of `word[i..]`.
    let mut best: Vec<Option<Split>> = vec![None; word.len() + 1];
    best[word.len()] = Some((0, None));
    for start in (0..word.len()).rev() {
        for (text, keyword) in KEYWORDS {
            if !allowed(text) || !word[start..].starts_with(text) {
                continue;
            }
            let Some((rest, _)) = best[start + text.len()] else {
                continue;
            };
            if best[start].is_none_or(|(count, _)| rest + 1 < count) {
                best[start] = Some((rest + 1, Some((keyword, text.len()))));
            }
        }
    }
    let mut out = Vec::new();
    let mut at = 0;
    while let Some((keyword, len)) = best[at]?.1 {
        out.push((keyword, len));
        at += len;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(word: &str) -> Option<Vec<Keyword>> {
        Some(
            split(word, Dialect::Standard)?
                .into_iter()
                .map(|(k, _)| k)
                .collect(),
        )
    }

    #[test]
    fn joined_keywords_split_into_the_fewest() {
        use Keyword::{CountSuccesses, DropLowest, Explode, ExplodeOnce, KeepHighest, Odd};
        assert_eq!(words("xcs"), Some(vec![Explode, CountSuccesses]));
        assert_eq!(words("XKH"), Some(vec![Explode, KeepHighest]));
        assert_eq!(words("xocs"), Some(vec![ExplodeOnce, CountSuccesses]));
        assert_eq!(words("xodd"), Some(vec![Explode, Odd]));
        assert_eq!(words("xod"), Some(vec![ExplodeOnce, DropLowest]));
    }

    #[test]
    fn a_word_that_split_before_a_keyword_was_added_splits_the_same() {
        use Keyword::{ExplodeCompounding, ExplodePenetrating, ExtraSuccess, Implode};
        let added = [
            ExplodePenetrating,
            ExplodeCompounding,
            ExtraSuccess,
            Implode,
        ];
        let old: Vec<&str> = KEYWORDS
            .iter()
            .filter(|(_, keyword)| !added.contains(keyword))
            .map(|(text, _)| *text)
            .collect();
        assert_eq!(old.len(), 21);
        for a in &old {
            for b in &old {
                for c in &old {
                    let split = words(&format!("{a}{b}{c}")).unwrap();
                    assert!(split.iter().all(|k| !added.contains(k)), "{a}{b}{c}");
                }
            }
        }
    }

    #[test]
    fn a_word_with_anything_else_in_it_is_refused() {
        for word in ["q", "khq", "qkh", "str", "xo_"] {
            assert_eq!(words(word), None, "{word}");
        }
    }

    #[test]
    fn a_long_word_splits_quickly() {
        assert_eq!(words(&"xod".repeat(300)).map(|w| w.len()), Some(600));
        assert_eq!(words(&format!("{}q", "rr".repeat(400))), None);
    }
}
