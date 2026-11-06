//! `sqlx::Error` → [`StoreError`] per `specs/007-storage/contracts/error-classification.md`.

use mbr_store_core::{Result, StoreError};
use sqlx::error::{DatabaseError, ErrorKind};
use sqlx::migrate::MigrateError;

/// Classify a driver error. Never includes connection strings: `Configuration` errors are
/// collapsed to a fixed message because sqlx may echo the URL in them.
#[must_use]
pub fn classify(e: sqlx::Error) -> StoreError {
    match e {
        sqlx::Error::Database(db) => classify_db(db),
        sqlx::Error::RowNotFound => StoreError::NotFound,
        sqlx::Error::PoolTimedOut => StoreError::unavailable("pool_timeout"),
        sqlx::Error::PoolClosed => StoreError::unavailable("pool_closed"),
        sqlx::Error::Io(_) => StoreError::unavailable("io"),
        sqlx::Error::Tls(_) => StoreError::unavailable("tls"),
        sqlx::Error::Protocol(_) => StoreError::unavailable("protocol"),
        sqlx::Error::WorkerCrashed => StoreError::unavailable("worker"),
        sqlx::Error::Migrate(m) => classify_migrate(*m),
        sqlx::Error::Configuration(_) => {
            StoreError::Config("invalid database configuration".into())
        }
        other => StoreError::other(other),
    }
}

/// Classify a migration error: a changed checksum is [`StoreError::MigrationDrift`], a failing
/// statement is classified like any other query, the rest is `Other`.
#[must_use]
pub fn classify_migrate(e: MigrateError) -> StoreError {
    match e {
        MigrateError::VersionMismatch(v) => StoreError::MigrationDrift { version: v },
        MigrateError::Execute(inner) | MigrateError::ExecuteMigration(inner, _) => classify(inner),
        other => StoreError::other(other),
    }
}

fn classify_db(db: Box<dyn DatabaseError>) -> StoreError {
    match db.kind() {
        ErrorKind::UniqueViolation | ErrorKind::ForeignKeyViolation => {
            return StoreError::Conflict {
                constraint: db.constraint().map(str::to_owned),
            };
        }
        _ => {}
    }
    let Some(code) = db.code().map(std::borrow::Cow::into_owned) else {
        return StoreError::Other(db.into_error());
    };
    match code.as_str() {
        "40001" | "40P01" => StoreError::unavailable("serialization"),
        c if c.starts_with("08") => StoreError::unavailable(code),
        "53300" | "57P01" | "57P02" | "57P03" | "57014" => StoreError::unavailable(code),
        #[cfg(feature = "sqlite")]
        "2067" | "1555" | "787" => StoreError::Conflict { constraint: None },
        #[cfg(feature = "sqlite")]
        "5" | "6" => StoreError::unavailable(if code == "5" { "busy" } else { "locked" }),
        _ => StoreError::Other(db.into_error()),
    }
}

/// `.classify()` on any `sqlx::Result`.
pub trait ResultExt<T> {
    /// Map the error through [`classify`].
    ///
    /// # Errors
    /// The classified [`StoreError`].
    fn classify(self) -> Result<T>;
}

impl<T> ResultExt<T> for std::result::Result<T, sqlx::Error> {
    fn classify(self) -> Result<T> {
        self.map_err(classify)
    }
}

impl<T> ResultExt<T> for std::result::Result<T, MigrateError> {
    fn classify(self) -> Result<T> {
        self.map_err(classify_migrate)
    }
}
