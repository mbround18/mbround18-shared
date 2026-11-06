//! The HMAC check and the delivery-id reader.

use std::time::SystemTime;

use hmac::{Hmac, Mac as _};
use http::HeaderMap;
use secrecy::{ExposeSecret as _, SecretString};
use sha2::Sha256;
use subtle::ConstantTimeEq as _;

use crate::{Scheme, Secrets, WebhookError};

/// Verify `body` against the signature header `scheme` reads.
///
/// The current secret is tried first, then the previous one while its window is open at `now`.
/// Comparison is constant time. Nothing about the body, the signature or the secrets is logged.
///
/// # Errors
/// [`WebhookError::MissingSignature`] without the header, [`WebhookError::MalformedSignature`]
/// when it is not 64 hex digits (optionally prefixed `sha256=`), and
/// [`WebhookError::SignatureMismatch`] when no accepted secret produces it.
pub fn verify(
    scheme: &Scheme,
    headers: &HeaderMap,
    body: &[u8],
    secrets: &Secrets,
    now: SystemTime,
) -> Result<(), WebhookError> {
    let span = tracing::debug_span!("auth.webhook_verify", auth.provider = scheme.name());
    let _entered = span.enter();
    let presented = parse_signature(scheme.signature_header(headers)?)?;
    if matches(&secrets.current, body, &presented) {
        return Ok(());
    }
    if let Some(previous) = secrets.previous_at(now)
        && matches(previous, body, &presented)
    {
        tracing::debug!("webhook signed with the previous secret inside its window");
        return Ok(());
    }
    tracing::debug!("webhook signature mismatch");
    Err(WebhookError::SignatureMismatch)
}

/// The delivery id `scheme` reads, trimmed; `None` when the header is absent or empty.
#[must_use]
pub fn delivery_id<'h>(scheme: &Scheme, headers: &'h HeaderMap) -> Option<&'h str> {
    scheme.delivery_header(headers)
}

fn matches(secret: &SecretString, body: &[u8], presented: &[u8; 32]) -> bool {
    let Ok(mut mac) =
        <Hmac<Sha256> as hmac::digest::KeyInit>::new_from_slice(secret.expose_secret().as_bytes())
    else {
        return false;
    };
    mac.update(body);
    let expected = mac.finalize().into_bytes();
    expected.as_slice().ct_eq(presented).into()
}

/// `sha256=<64 hex>` or `<64 hex>` → the 32 raw bytes.
fn parse_signature(value: &str) -> Result<[u8; 32], WebhookError> {
    let hex = value.trim();
    let hex = hex.strip_prefix("sha256=").unwrap_or(hex);
    if hex.len() != 64 {
        return Err(WebhookError::MalformedSignature);
    }
    let mut out = [0u8; 32];
    let (pairs, _) = hex.as_bytes().as_chunks::<2>();
    for (slot, [hi, lo]) in out.iter_mut().zip(pairs) {
        *slot = (nibble(*hi)? << 4) | nibble(*lo)?;
    }
    Ok(out)
}

const fn nibble(c: u8) -> Result<u8, WebhookError> {
    match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10),
        _ => Err(WebhookError::MalformedSignature),
    }
}
