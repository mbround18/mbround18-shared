//! Folding text so look-alikes, leetspeak and spacing read as plain words.

use unicode_normalization::UnicodeNormalization;

/// NFKC, lower case, then letters from other scripts that look like Latin
/// ones, and dashes, to their plain forms.
pub(crate) fn fold(text: &str) -> String {
    text.nfkc()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            // Cyrillic, then Greek, look-alikes of each Latin letter.
            'а' | 'α' => 'a',
            'в' | 'β' => 'b',
            'с' => 'c',
            'ԁ' => 'd',
            'е' | 'ё' | 'ε' => 'e',
            'һ' => 'h',
            'і' | 'ї' | 'ι' => 'i',
            'ј' => 'j',
            'к' | 'κ' => 'k',
            'ӏ' => 'l',
            'м' => 'm',
            'о' | 'ο' => 'o',
            'р' | 'ρ' => 'p',
            'ѕ' => 's',
            'т' | 'τ' => 't',
            'υ' => 'u',
            'ν' => 'v',
            'х' | 'χ' => 'x',
            'у' => 'y',
            // Dashes
            '‐' | '‑' | '‒' | '–' | '—' | '―' | '−' => '-',
            c => c,
        })
        .collect()
}

/// Words for matching a list: leetspeak read as letters, runs of single
/// letters (`z o r b`, `z.o.r.b`) joined, repeated letters collapsed.
pub(crate) fn word_tokens(folded: &str) -> Vec<String> {
    let unleet: String = folded
        .chars()
        .map(|c| match c {
            '0' => 'o',
            '1' => 'i',
            '3' => 'e',
            '4' | '@' => 'a',
            '5' | '$' => 's',
            c => c,
        })
        .collect();

    let mut tokens: Vec<String> = Vec::new();
    let mut singles = String::new();
    for word in unleet.split(|c: char| !c.is_alphabetic()) {
        if word.is_empty() {
            continue;
        }
        if word.chars().count() == 1 {
            singles.push_str(word);
            continue;
        }
        if !singles.is_empty() {
            tokens.push(std::mem::take(&mut singles));
        }
        tokens.push(word.to_owned());
    }
    if !singles.is_empty() {
        tokens.push(singles);
    }

    for token in &mut tokens {
        let mut collapsed = String::with_capacity(token.len());
        let mut last = None;
        for c in token.chars() {
            if last != Some(c) {
                collapsed.push(c);
            }
            last = Some(c);
        }
        *token = collapsed;
    }
    tokens
}
