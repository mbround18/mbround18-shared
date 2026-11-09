//! One pure function per format (FR-102). `None` means "not mine"; a `Some` reading is
//! normalised by the caller.

use crate::{Format, Reading};

/// SEMA/AAPEX 2026: `badge$code$first$last$company...`, at least 5 fields, all-digit badge
/// (FR-103). The code (field 1) is not read; fields 4 onwards are rejoined with `$`.
#[must_use]
pub fn sema2026(raw: &str) -> Option<Reading> {
    let fields: Vec<&str> = raw.trim().split('$').collect();
    if fields.len() < 5 {
        return None;
    }
    let badge = fields[0].trim();
    if badge.is_empty() || !badge.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Reading {
        id: Some(badge.to_owned()),
        name: Some(format!("{} {}", fields[2], fields[3])),
        organization: Some(fields[4..].join("$")),
        ..Reading::empty(Format::Sema2026)
    })
}

/// Undo vCard text escapes (`\,`, `\;`, `\\`, `\n`).
fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push(' '),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Split on `sep` where it is not escaped by a backslash; escapes are kept for [`unescape`].
fn split_unescaped(v: &str, sep: char) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut escaped = false;
    for c in v.chars() {
        if escaped {
            if let Some(p) = parts.last_mut() {
                p.push('\\');
                p.push(c);
            }
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == sep {
            parts.push(String::new());
        } else if let Some(p) = parts.last_mut() {
            p.push(c);
        }
    }
    parts
}

fn set_first(slot: &mut Option<String>, value: String) {
    if slot.is_none() && !value.trim().is_empty() {
        *slot = Some(value);
    }
}

/// vCard: `FN` over `N` (`last;first;...`), `ORG` with `;` as spaces, the first `EMAIL`, `TEL`
/// and `URL`, parameters and group prefixes stripped (FR-104).
#[must_use]
pub fn vcard(raw: &str) -> Option<Reading> {
    let text = raw.trim_start();
    if !text
        .get(..11)
        .is_some_and(|h| h.eq_ignore_ascii_case("BEGIN:VCARD"))
    {
        return None;
    }
    // Unfold: a line starting with a space or tab continues the previous one.
    let mut lines: Vec<String> = Vec::new();
    for line in text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)) {
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(prev)) => prev.push_str(rest),
            _ => lines.push(line.to_owned()),
        }
    }
    let mut r = Reading::empty(Format::Vcard);
    let (mut full, mut structured) = (None, None);
    for line in &lines {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let name = key.split(';').next().unwrap_or_default();
        let name = name
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        match name.as_str() {
            "FN" => set_first(&mut full, unescape(value)),
            "N" => {
                let parts = split_unescaped(value, ';');
                let last = parts.first().map(|p| unescape(p)).unwrap_or_default();
                let first = parts.get(1).map(|p| unescape(p)).unwrap_or_default();
                set_first(&mut structured, format!("{first} {last}"));
            }
            "ORG" => {
                let parts: Vec<String> = split_unescaped(value, ';')
                    .iter()
                    .map(|p| unescape(p))
                    .collect();
                set_first(&mut r.organization, parts.join(" "));
            }
            "EMAIL" => set_first(&mut r.email, unescape(value)),
            "TEL" => set_first(
                &mut r.phone,
                unescape(value.strip_prefix("tel:").unwrap_or(value)),
            ),
            "URL" => set_first(&mut r.url, unescape(value)),
            _ => {}
        }
    }
    r.name = full.or(structured);
    Some(r)
}

/// MECARD: `N:last,first`, `ORG`, `EMAIL`, `TEL` and `URL` (FR-105).
#[must_use]
pub fn mecard(raw: &str) -> Option<Reading> {
    let text = raw.trim();
    let body = text
        .get(..7)
        .filter(|h| h.eq_ignore_ascii_case("MECARD:"))
        .map(|_| &text[7..])?;
    let mut r = Reading::empty(Format::Mecard);
    for field in split_unescaped(body, ';') {
        let Some((key, value)) = field.split_once(':') else {
            continue;
        };
        match key.trim().to_ascii_uppercase().as_str() {
            "N" => {
                let parts = split_unescaped(value, ',');
                let last = parts.first().map(|p| unescape(p)).unwrap_or_default();
                let first = parts.get(1).map(|p| unescape(p)).unwrap_or_default();
                set_first(&mut r.name, format!("{first} {last}"));
            }
            "ORG" => set_first(&mut r.organization, unescape(value)),
            "EMAIL" => set_first(&mut r.email, unescape(value)),
            "TEL" => set_first(&mut r.phone, unescape(value)),
            "URL" => set_first(&mut r.url, unescape(value)),
            _ => {}
        }
    }
    Some(r)
}

/// An `http://` or `https://` URL with no whitespace: sets `url` only (FR-106).
#[must_use]
pub fn url(raw: &str) -> Option<Reading> {
    let t = raw.trim();
    let lower = t.get(..8).unwrap_or(t).to_ascii_lowercase();
    let scheme = lower.starts_with("https://") || lower.starts_with("http://");
    let has_host = t
        .split_once("://")
        .is_some_and(|(_, rest)| !rest.is_empty());
    (scheme && has_host && !t.chars().any(char::is_whitespace)).then(|| Reading {
        url: Some(t.to_owned()),
        ..Reading::empty(Format::Url)
    })
}

/// The recogniser for `format`; `None` for [`Format::Unknown`].
#[must_use]
pub fn for_format(format: Format) -> Option<fn(&str) -> Option<Reading>> {
    match format {
        Format::Sema2026 => Some(sema2026),
        Format::Vcard => Some(vcard),
        Format::Mecard => Some(mecard),
        Format::Url => Some(url),
        Format::Unknown => None,
    }
}
