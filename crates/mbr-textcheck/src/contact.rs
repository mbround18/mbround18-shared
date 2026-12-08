//! The built-in detectors: email addresses, phone numbers and links.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::Finding;

/// Top-level domains a bare `label.tld` is a link for. Short and reviewable:
/// a longer list catches more and flags more ordinary text.
pub const TLDS: [&str; 19] = [
    "com", "net", "org", "io", "co", "us", "me", "tv", "gg", "ly", "app", "link", "xyz", "info",
    "biz", "live", "page", "site", "ru",
];

/// Compile a pattern that is a constant of this module.
#[allow(
    clippy::expect_used,
    reason = "the patterns are constants; every one is exercised by the tests"
)]
fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid built-in pattern")
}

/// `name@host.tld`, `name (at) host (dot) tld`, `name[at]host[dot]tld`.
static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r"[a-z0-9._%+-]+\s*(?:@|\(at\)|\[at\])\s*[a-z0-9.-]+?\s*(?:\.|\(dot\)|\[dot\]|\sdot\s)\s*[a-z]{2,}",
    )
});

/// `name at host dot tld` and `name at host.tld`. A plain-word "at" is
/// common, so the ending must be a listed top-level domain.
static EMAIL_SPELLED: LazyLock<Regex> = LazyLock::new(|| {
    compile(&format!(
        r"\b[a-z0-9._%+-]+\s+at\s+[a-z0-9-]+(?:\s*(?:\(dot\)|\[dot\])\s*|\s+dot\s+|\.)(?:{})\b",
        TLDS.join("|")
    ))
});

/// A run of digits with phone separators between them.
static PHONE: LazyLock<Regex> = LazyLock::new(|| compile(r"[0-9](?:[\s.()+-]*[0-9])+"));

static SCHEME: LazyLock<Regex> = LazyLock::new(|| compile(r"\b[a-z][a-z0-9+.-]*://"));

static WWW: LazyLock<Regex> = LazyLock::new(|| compile(r"\bwww\."));

/// `label.tld` written together, or `label dot tld` / `label (dot) tld`.
/// A dot followed by a space is a sentence ending ("loved it. me too").
static BARE_DOMAIN: LazyLock<Regex> = LazyLock::new(|| {
    compile(&format!(
        r"\b[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\.|\s*(?:\(dot\)|\[dot\])\s*|\s+dot\s+)(?:{})\b",
        TLDS.join("|")
    ))
});

/// Run the email, phone and link detectors over already-folded text.
pub(crate) fn detect(folded: &str, found: &mut BTreeSet<Finding>) {
    // An address is one finding, not an address and a link: blank it out
    // before looking for links and numbers.
    let mut rest = folded.to_owned();
    for re in [&*EMAIL, &*EMAIL_SPELLED] {
        let spans: Vec<_> = re.find_iter(&rest).map(|m| m.range()).collect();
        for span in spans {
            found.insert(Finding::Email);
            let blank = " ".repeat(span.len());
            rest.replace_range(span, &blank);
        }
    }

    if PHONE.find_iter(&rest).any(|m| is_phone(m.as_str())) || spelled_phone(&rest) {
        found.insert(Finding::Phone);
    }

    if [&*SCHEME, &*WWW, &*BARE_DOMAIN]
        .iter()
        .any(|re| re.is_match(&rest))
    {
        found.insert(Finding::Link);
    }
}

/// Seven or more digits, unless every group is a four-digit year
/// (`1999-2004`).
fn is_phone(run: &str) -> bool {
    let digits = run.chars().filter(char::is_ascii_digit).count();
    if digits < 7 {
        return false;
    }
    let all_years = run
        .split(|c: char| !c.is_ascii_digit())
        .filter(|g| !g.is_empty())
        .all(|g| g.len() == 4 && matches!(g.parse::<u32>(), Ok(1900..=2099)));
    !all_years
}

/// Seven or more digits written as words in a row.
fn spelled_phone(text: &str) -> bool {
    const DIGITS: [&str; 11] = [
        "zero", "oh", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
    ];
    let mut run = 0;
    for token in text.split(|c: char| !c.is_alphanumeric()) {
        if token.is_empty() {
            continue;
        }
        if DIGITS.contains(&token) {
            run += 1;
            if run >= 7 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}
