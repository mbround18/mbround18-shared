use crate::OfflineError;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// Parse `Retry-After` (delta-seconds or IMF-fixdate, RFC 9110 §10.2.3) into milliseconds from
/// `now_ms`. A date in the past gives `0`. The obsolete RFC 850 and asctime forms are refused.
///
/// # Errors
/// [`OfflineError::InvalidRetryAfter`] for anything else.
pub fn parse_retry_after(value: &str, now_ms: i64) -> Result<u64, OfflineError> {
    let v = value.trim();
    if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
        return v
            .parse::<u64>()
            .map(|s| s.saturating_mul(1000))
            .map_err(|_| OfflineError::InvalidRetryAfter);
    }
    let at = imf_fixdate_ms(v).ok_or(OfflineError::InvalidRetryAfter)?;
    Ok(u64::try_from(at.saturating_sub(now_ms)).unwrap_or(0))
}

fn num(s: &str) -> Option<i64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// `Sun, 06 Nov 1994 08:49:37 GMT` → Unix ms.
fn imf_fixdate_ms(v: &str) -> Option<i64> {
    let (day_name, rest) = v.split_once(", ")?;
    if !DAYS.contains(&day_name) {
        return None;
    }
    let parts: Vec<&str> = rest.split(' ').collect();
    let [day, month, year, time, "GMT"] = parts.as_slice() else {
        return None;
    };
    if day.len() != 2 || year.len() != 4 || time.len() != 8 {
        return None;
    }
    let day = num(day)?;
    let month = i64::try_from(MONTHS.iter().position(|m| m == month)? + 1).ok()?;
    let year = num(year)?;
    let hms: Vec<&str> = time.split(':').collect();
    let [h, m, s] = hms.as_slice() else {
        return None;
    };
    let (h, m, s) = (num(h)?, num(m)?, num(s)?);
    if h > 23 || m > 59 || s > 60 || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    ((days_from_civil(year, month, day) * 24 + h) * 60 + m)
        .checked_mul(60)?
        .checked_add(s)?
        .checked_mul(1000)
}

const fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
const fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
