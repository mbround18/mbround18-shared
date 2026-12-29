use std::fmt::Write as _;
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};

use crate::VerifyError;

/// The largest record accepted, in bytes.
pub const MAX_RECORD_BYTES: usize = 64 * 1024;

/// The record format this crate reads and writes.
pub const RECORD_VERSION: u64 = 1;

/// The largest integer JavaScript holds exactly.
const MAX_INTEGER: u64 = (1 << 53) - 1;

/// What is being approved: who it is for, a unique id, an expiry and the caller's own body.
///
/// Its canonical bytes are JSON with sorted ASCII keys, no whitespace, and only integers from
/// -(2^53-1) to 2^53-1: a subset of RFC 8785, so any RFC 8785 encoder produces the same bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRecord {
    context: String,
    id: String,
    expires_at: u64,
    body: Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    v: u64,
    context: String,
    id: String,
    expires_at: u64,
    body: Map<String, Value>,
}

impl ApprovalRecord {
    /// A record for `context` (which application and purpose, such as `sessionops.approval`).
    /// `id` must be unique; `expires_at` is in Unix seconds.
    ///
    /// # Errors
    /// `invalid_record` for an empty context or id, or a body with a non-ASCII key, a fraction,
    /// an integer outside ±(2^53-1) or too much nesting; `record_too_large`.
    pub fn new(
        context: impl Into<String>,
        id: impl Into<String>,
        expires_at: u64,
        body: Map<String, Value>,
    ) -> Result<Self, VerifyError> {
        let record = Self {
            context: context.into(),
            id: id.into(),
            expires_at,
            body,
        };
        // Reading it back here means a record that can be made can also be verified.
        Self::parse(&record.encode()?)
    }

    /// Read a record from its canonical bytes.
    ///
    /// # Errors
    /// `invalid_record` for anything but the one canonical form; `record_too_large`.
    pub fn parse(bytes: &[u8]) -> Result<Self, VerifyError> {
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(VerifyError::RecordTooLarge);
        }
        let envelope: Envelope = serde_json::from_slice(bytes)
            .map_err(|_| VerifyError::InvalidRecord("not an approval record"))?;
        if envelope.v != RECORD_VERSION {
            return Err(VerifyError::InvalidRecord("unknown version"));
        }
        let record = Self {
            context: envelope.context,
            id: envelope.id,
            expires_at: envelope.expires_at,
            body: envelope.body,
        };
        if record.encode()? != bytes {
            return Err(VerifyError::InvalidRecord("not in canonical form"));
        }
        Ok(record)
    }

    /// The canonical bytes: what to send to a verifier.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        // Both constructors encoded it successfully, and it can't change afterwards.
        self.encode().unwrap_or_default()
    }

    /// The `WebAuthn` challenge: the SHA-256 of [`Self::to_bytes`].
    #[must_use]
    pub fn challenge(&self) -> [u8; 32] {
        Sha256::digest(self.to_bytes()).into()
    }

    /// Which application and purpose the record is for.
    #[must_use]
    pub fn context(&self) -> &str {
        &self.context
    }

    /// The unique id. Accept each one once.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The expiry in Unix seconds.
    #[must_use]
    pub const fn expires_at(&self) -> u64 {
        self.expires_at
    }

    /// Whether the record has expired at `now`.
    #[must_use]
    pub fn is_expired(&self, now: SystemTime) -> bool {
        self.remaining(now).is_zero()
    }

    /// How long the record is still valid at `now`; zero once expired.
    #[must_use]
    pub fn remaining(&self, now: SystemTime) -> Duration {
        let now = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        Duration::from_secs(self.expires_at).saturating_sub(now)
    }

    /// What is approved, as the application defined it.
    #[must_use]
    pub const fn body(&self) -> &Map<String, Value> {
        &self.body
    }

    fn encode(&self) -> Result<Vec<u8>, VerifyError> {
        if self.context.is_empty() || self.id.is_empty() {
            return Err(VerifyError::InvalidRecord("empty context or id"));
        }
        if self.expires_at > MAX_INTEGER {
            return Err(VerifyError::InvalidRecord("integer out of range"));
        }
        let mut out = String::from("{\"body\":");
        write_object(&mut out, &self.body)?;
        out.push_str(",\"context\":");
        write_string(&mut out, &self.context);
        out.push_str(",\"expires_at\":");
        out.push_str(&self.expires_at.to_string());
        out.push_str(",\"id\":");
        write_string(&mut out, &self.id);
        out.push_str(",\"v\":");
        out.push_str(&RECORD_VERSION.to_string());
        out.push('}');
        Ok(out.into_bytes())
    }
}

fn write_value(out: &mut String, value: &Value) -> Result<(), VerifyError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            let n = n
                .as_i64()
                .ok_or(VerifyError::InvalidRecord("not an exact integer"))?;
            if n.unsigned_abs() > MAX_INTEGER {
                return Err(VerifyError::InvalidRecord("integer out of range"));
            }
            out.push_str(&n.to_string());
        }
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(out, item)?;
            }
            out.push(']');
        }
        Value::Object(map) => write_object(out, map)?,
    }
    Ok(())
}

/// Sorts the keys itself: `serde_json`'s map keeps insertion order when any crate in the build
/// turns on `preserve_order`.
fn write_object(out: &mut String, map: &Map<String, Value>) -> Result<(), VerifyError> {
    let mut entries: Vec<_> = map.iter().collect();
    entries.sort_unstable_by_key(|(key, _)| key.as_str());
    out.push('{');
    for (i, (key, value)) in entries.into_iter().enumerate() {
        if !key.is_ascii() {
            return Err(VerifyError::InvalidRecord("non-ASCII key"));
        }
        if i > 0 {
            out.push(',');
        }
        write_string(out, key);
        out.push(':');
        write_value(out, value)?;
    }
    out.push('}');
    Ok(())
}

/// RFC 8785 §3.2.2.2: short escapes where JSON has them, `\u00xx` for the other control
/// characters, everything else as is.
fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if u32::from(c) < 0x20 => {
                // Writing to a `String` cannot fail.
                let _ = write!(out, r"\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
