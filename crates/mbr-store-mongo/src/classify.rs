//! Driver error → [`StoreError`] mapping (`specs/007-storage/contracts/error-classification.md`).

use mbr_store_core::{Result, StoreError};
use mongodb::error::{
    Error, ErrorKind, RETRYABLE_WRITE_ERROR, TRANSIENT_TRANSACTION_ERROR, WriteFailure,
};

const DUPLICATE_KEY: i32 = 11000;
/// Server codes the driver itself treats as retryable (not-primary, shutdown, interrupted …).
const RETRYABLE_CODES: [i32; 13] = [
    11600, 11602, 10107, 13435, 13436, 189, 91, 7, 6, 89, 9001, 134, 262,
];
/// `Unauthorized`, `AuthenticationFailed`.
const AUTH_CODES: [i32; 2] = [13, 18];
/// `IndexOptionsConflict`, `IndexKeySpecsConflict`.
const INDEX_CONFLICT_CODES: [i32; 2] = [85, 86];

/// Map a driver error.
///
/// - duplicate key (`11000`) on a write, insert-many, bulk write or command → `Conflict` with the
///   index name parsed from the server message;
/// - server selection, I/O, DNS, pool-cleared, retryable labels and retryable server codes →
///   `Unavailable` (retryable);
/// - authentication, invalid arguments, TLS config and index definition conflicts → `Config`
///   with a fixed message (never the URI);
/// - everything else → `Other`.
#[must_use]
pub fn classify(e: Error) -> StoreError {
    if e.contains_label(RETRYABLE_WRITE_ERROR) || e.contains_label(TRANSIENT_TRANSACTION_ERROR) {
        return StoreError::Unavailable("mongodb: retryable".into());
    }
    match e.kind.as_ref() {
        ErrorKind::Write(WriteFailure::WriteError(we)) if we.code == DUPLICATE_KEY => {
            StoreError::Conflict {
                constraint: index_name(&we.message),
            }
        }
        ErrorKind::InsertMany(im) => im
            .write_errors
            .as_ref()
            .and_then(|errs| errs.iter().find(|w| w.code == DUPLICATE_KEY))
            .map_or_else(
                || StoreError::other(e.clone()),
                |w| StoreError::Conflict {
                    constraint: index_name(&w.message),
                },
            ),
        ErrorKind::BulkWrite(bw) => bw
            .write_errors
            .values()
            .find(|w| w.code == DUPLICATE_KEY)
            .map_or_else(
                || StoreError::other(e.clone()),
                |w| StoreError::Conflict {
                    constraint: index_name(&w.message),
                },
            ),
        ErrorKind::Command(c) if c.code == DUPLICATE_KEY => StoreError::Conflict {
            constraint: index_name(&c.message),
        },
        ErrorKind::Command(c) if RETRYABLE_CODES.contains(&c.code) => {
            StoreError::Unavailable(format!("mongodb: server code {}", c.code).into())
        }
        ErrorKind::Command(c) if AUTH_CODES.contains(&c.code) => {
            StoreError::Config("mongodb authentication failed".into())
        }
        ErrorKind::Command(c) if INDEX_CONFLICT_CODES.contains(&c.code) => StoreError::Config(
            "index definition conflicts with an existing index of the same name".into(),
        ),
        ErrorKind::ServerSelection { .. } => {
            StoreError::Unavailable("mongodb: server selection".into())
        }
        ErrorKind::Io(_) => StoreError::Unavailable("mongodb: io".into()),
        ErrorKind::DnsResolve { .. } => StoreError::Unavailable("mongodb: dns".into()),
        ErrorKind::ConnectionPoolCleared { .. } => {
            StoreError::Unavailable("mongodb: pool cleared".into())
        }
        ErrorKind::Authentication { .. } => {
            StoreError::Config("mongodb authentication failed".into())
        }
        ErrorKind::InvalidArgument { .. } => StoreError::Config("invalid mongodb argument".into()),
        ErrorKind::InvalidTlsConfig { .. } => {
            StoreError::Config("invalid mongodb TLS configuration".into())
        }
        _ => StoreError::other(e),
    }
}

/// `E11000 duplicate key error collection: db.c index: email_1 dup key: {…}` → `email_1`.
fn index_name(message: &str) -> Option<String> {
    let rest = message.split_once("index: ")?.1;
    let name = rest.split_whitespace().next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// `.classify()` on driver results.
pub trait ResultExt<T> {
    /// Map the error through [`classify`].
    ///
    /// # Errors
    /// The classified error.
    fn classify(self) -> Result<T>;
}

impl<T> ResultExt<T> for std::result::Result<T, Error> {
    fn classify(self) -> Result<T> {
        self.map_err(classify)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_index_name() {
        assert_eq!(
            index_name(
                "E11000 duplicate key error collection: t.c index: email_1 dup key: { email: \"a\" }"
            ),
            Some("email_1".to_owned())
        );
        assert_eq!(index_name("E11000 duplicate key error"), None);
    }
}
