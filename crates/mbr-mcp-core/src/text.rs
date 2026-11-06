//! Short, honest renderings of sizes, counts and ages for tool output.

use std::time::Duration;

use crate::{Error, Result};

/// Bytes in binary units, one decimal only below 10: `812B`, `1.5K`, `9.3K`, `42G`.
#[must_use]
pub fn human(bytes: u64) -> String {
    const UNITS: [(u64, &str); 4] = [
        (1024 * 1024 * 1024 * 1024, "T"),
        (1024 * 1024 * 1024, "G"),
        (1024 * 1024, "M"),
        (1024, "K"),
    ];
    for (scale, suffix) in UNITS {
        if bytes >= scale {
            let whole = bytes / scale;
            let tenths = (bytes % scale) * 10 / scale;
            return if whole < 10 && tenths > 0 {
                format!("{whole}.{tenths}{suffix}")
            } else {
                format!("{whole}{suffix}")
            };
        }
    }
    format!("{bytes}B")
}

/// Counts in full below 1000, then thousands: `999`, `8.6k`, `12k`, `1500k`.
#[must_use]
pub fn compact_count(count: usize) -> String {
    if count < 1000 {
        return count.to_string();
    }
    let thousands = count / 1000;
    let hundreds = (count % 1000) / 100;
    if thousands < 10 && hundreds > 0 {
        format!("{thousands}.{hundreds}k")
    } else {
        format!("{thousands}k")
    }
}

/// `1 container`, `0 containers`: appends `s` unless the count is one.
#[must_use]
pub fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("{count} {word}")
    } else {
        format!("{count} {word}s")
    }
}

/// An age in its largest whole unit: `9s`, `3m`, `5h`, `9d`.
#[must_use]
pub fn short_duration(duration: Duration) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    match duration.as_secs() {
        s if s < MINUTE => format!("{s}s"),
        s if s < HOUR => format!("{}m", s / MINUTE),
        s if s < DAY => format!("{}h", s / HOUR),
        s => format!("{}d", s / DAY),
    }
}

/// One line of at most `max` characters: newlines and tabs become spaces, and an overlong
/// value ends in `…`.
#[must_use]
pub fn elide(value: &str, max: usize) -> String {
    let flattened = value.replace(['\n', '\r', '\t'], " ");
    if flattened.chars().count() <= max {
        return flattened;
    }
    let kept: String = flattened.chars().take(max.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// Parses Docker-style sizes (`0B`, `41.2MB`, `1.23GB`, binary multiples) back into bytes.
///
/// # Errors
///
/// [`Error::ParseSize`] for anything without a leading number or with an unknown unit.
pub fn parse_size(value: &str) -> Result<u64> {
    let fail = || Error::ParseSize {
        input: value.to_owned(),
    };
    let trimmed = value.trim();
    let digits: String = trimmed
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if digits.is_empty() {
        return Err(fail());
    }
    let number: f64 = digits.parse().map_err(|_| fail())?;
    let unit: String = trimmed[digits.len()..]
        .trim()
        .chars()
        .filter(char::is_ascii_alphabetic)
        .collect();
    let scale = match unit.to_ascii_uppercase().as_str() {
        "B" | "" => 1.0,
        "KB" | "K" | "KIB" => 1024.0,
        "MB" | "M" | "MIB" => 1024.0 * 1024.0,
        "GB" | "G" | "GIB" => 1024.0 * 1024.0 * 1024.0,
        "TB" | "T" | "TIB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return Err(fail()),
    };
    // Truncation toward zero is the reference behaviour (dockerops); the number is
    // non-negative because only digits and '.' were accepted.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok((number * scale) as u64)
}
