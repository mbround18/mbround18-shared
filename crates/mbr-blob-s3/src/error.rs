//! `object_store::Error` → `BlobError`, with URL scrubbing.

use mbr_blob_core::{BlobError, scrub_url_str};

/// An error message with every URL cut at its query string.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct Scrubbed(pub(crate) String);

/// Cut every URL in `text` at its `?` and drop any `X-Amz-Signature=…` / `Signature=…` token,
/// so a presigned URL can never leak through an error message or log line.
#[must_use]
pub fn scrub_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if token.is_empty() {
            return;
        }
        if token.contains("://") {
            out.push_str(&scrub_url_str(token));
        } else {
            for (i, pair) in token.split('&').enumerate() {
                if i > 0 {
                    out.push('&');
                }
                match pair.split_once('=') {
                    Some((name, _)) if name.to_ascii_lowercase().ends_with("signature") => {
                        out.push_str(name);
                        out.push_str("=<redacted>");
                    }
                    _ => out.push_str(pair),
                }
            }
        }
        token.clear();
    };
    for c in text.chars() {
        if c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | ',') {
            flush(&mut token, &mut out);
            out.push(c);
        } else {
            token.push(c);
        }
    }
    flush(&mut token, &mut out);
    out
}

/// Map a driver error per `contracts/error-classification.md`. Messages are scrubbed.
#[must_use]
pub fn classify(e: object_store::Error) -> BlobError {
    use object_store::Error as E;
    match e {
        E::NotFound { .. } => BlobError::NotFound,
        E::AlreadyExists { .. } | E::Precondition { .. } => BlobError::AlreadyExists,
        E::NotSupported { .. } | E::NotImplemented { .. } => {
            BlobError::Unsupported("object_store: operation not supported by this backend")
        }
        E::InvalidPath { source } => BlobError::invalid_key(scrub_text(&source.to_string())),
        E::PermissionDenied { .. } | E::Unauthenticated { .. } => BlobError::Config(
            "S3: access denied; check S3_ACCESS_KEY_ID / S3_SECRET_ACCESS_KEY and bucket policy"
                .into(),
        ),
        E::Generic { store, source } => classify_generic(store, &*source),
        other => BlobError::Other(Box::new(Scrubbed(scrub_text(&other.to_string())))),
    }
}

fn classify_generic(
    store: &'static str,
    source: &(dyn std::error::Error + Send + Sync + 'static),
) -> BlobError {
    let message = scrub_text(&source.to_string());
    if message.contains("NoSuchBucket") {
        return BlobError::Config(format!("{store}: bucket does not exist"));
    }
    if let Some(status) = http_status(&message) {
        return match status {
            401 | 403 => BlobError::Config(format!(
                "{store}: access denied ({status}); check S3_ACCESS_KEY_ID / S3_SECRET_ACCESS_KEY"
            )),
            404 => BlobError::NotFound,
            409 | 412 => BlobError::AlreadyExists,
            429 | 500..=599 => BlobError::Unavailable(format!("{store}: HTTP {status}").into()),
            _ => BlobError::Other(Box::new(Scrubbed(message))),
        };
    }
    let lower = message.to_ascii_lowercase();
    if [
        "timed out",
        "timeout",
        "connect",
        "dns",
        "connection",
        "reset",
        "broken pipe",
        "retries",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        return BlobError::Unavailable(message.into());
    }
    BlobError::Other(Box::new(Scrubbed(message)))
}

/// The status in `object_store`'s retry error text (`Server returned non-2xx status code: 403
/// Forbidden: …`), if any.
fn http_status(message: &str) -> Option<u16> {
    let rest = message.split("status code: ").nth(1)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|s| (100..600).contains(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_parsing() {
        assert_eq!(
            http_status(
                "Generic S3 error: Server returned non-2xx status code: 403 Forbidden: <xml/>"
            ),
            Some(403)
        );
        assert_eq!(http_status("no status here"), None);
    }

    #[test]
    fn scrubs_urls_and_signatures() {
        let text = "error sending request for url (https://s3.example/b/k?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Signature=abc123): timed out";
        let scrubbed = scrub_text(text);
        assert_eq!(
            scrubbed,
            "error sending request for url (https://s3.example/b/k): timed out"
        );
        assert_eq!(
            scrub_text("X-Amz-Signature=deadbeef&other=1"),
            "X-Amz-Signature=<redacted>&other=1"
        );
        assert_eq!(scrub_text("plain words"), "plain words");
    }
}
