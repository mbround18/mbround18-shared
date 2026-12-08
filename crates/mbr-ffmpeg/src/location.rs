//! The point a phone recorded in a file (ISO 6709). Pure, apart from the
//! ffprobe call in [`crate::run`].
//!
//! A separate ffprobe call reads only two format tags, and the point is
//! parsed here and handed back in memory. Nothing in this crate logs it:
//! a location is personal data, so callers should turn it into whatever they
//! need (a distance, say) and drop it.

use std::{ffi::OsString, path::Path};

use serde::Deserialize;

/// The format tags that carry a recorded point: Android and older iOS write
/// `location`, newer iOS the `QuickTime` key.
pub const TAGS: [&str; 2] = ["location", "com.apple.quicktime.location.ISO6709"];

/// The warning a malformed tag gives; never its value.
pub const MALFORMED: &str = "location_malformed";

/// The ffprobe arguments for `path`: the two tags and nothing else.
#[must_use]
pub fn args(path: &Path) -> Vec<OsString> {
    let entries = format!("format_tags={}", TAGS.join(","));
    let mut args: Vec<OsString> = [
        "-v",
        "error",
        "-hide_banner",
        "-print_format",
        "json",
        "-show_entries",
        entries.as_str(),
    ]
    .iter()
    .map(OsString::from)
    .collect();
    args.push(path.as_os_str().to_owned());
    args
}

/// What a file records. `Malformed` is a tag that is there but unreadable,
/// treated as no point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Recorded {
    /// Neither tag is present.
    Nothing,
    /// A point, in decimal degrees.
    Point {
        /// Latitude, -90 to 90.
        lat: f64,
        /// Longitude, -180 to 180.
        lng: f64,
    },
    /// A tag is present but unreadable; report [`MALFORMED`], never its value.
    Malformed,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    format: Format,
}

#[derive(Deserialize, Default)]
struct Format {
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
}

/// Read ffprobe's answer. The `QuickTime` key wins over `location` when both
/// are there; tag names are matched without regard to case.
#[must_use]
pub fn parse(json: &[u8]) -> Recorded {
    let Ok(answer) = serde_json::from_slice::<Answer>(json) else {
        return Recorded::Malformed;
    };
    let tag = |name: &str| {
        answer
            .format
            .tags
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    tag(TAGS[1])
        .or_else(|| tag(TAGS[0]))
        .map_or(Recorded::Nothing, |raw| {
            iso6709(raw).map_or(Recorded::Malformed, |(lat, lng)| Recorded::Point {
                lat,
                lng,
            })
        })
}

/// `±DD.DDDD±DDD.DDDD`, then an optional `±altitude` and an optional `/`
/// (ISO 6709 Annex H, decimal degrees). Degrees-and-minutes forms, other
/// widths and out-of-range values are `None`.
#[must_use]
pub fn iso6709(raw: &str) -> Option<(f64, f64)> {
    let s = raw.trim();
    let s = s.strip_suffix('/').unwrap_or(s);
    // Split before every sign: "+45.5-122.6+12.0" -> ["+45.5", "-122.6", "+12.0"].
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, c) in s.char_indices() {
        if (c == '+' || c == '-') && i > start {
            parts.push(&s[start..i]);
            start = i;
        }
    }
    parts.push(&s[start..]);
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let degrees = |part: &str, whole: usize, max: f64| -> Option<f64> {
        let sign = match part.as_bytes().first()? {
            b'+' => 1.0,
            b'-' => -1.0,
            _ => return None,
        };
        let body = &part[1..];
        let (int, frac) = body.split_once('.').unwrap_or((body, ""));
        if int.len() != whole
            || !int.bytes().all(|b| b.is_ascii_digit())
            || !frac.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let v: f64 = body.parse().ok()?;
        (v <= max).then_some(sign * v)
    };
    let lat = degrees(parts[0], 2, 90.0)?;
    let lng = degrees(parts[1], 3, 180.0)?;
    if let Some(alt) = parts.get(2) {
        let body = alt.get(1..)?;
        if body.is_empty()
            || body.parse::<f64>().is_err()
            || !body.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        {
            return None;
        }
    }
    Some((lat, lng))
}
