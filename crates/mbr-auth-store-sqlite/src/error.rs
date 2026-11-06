//! Error mapping: `sqlx` failures onto the `StoreError` table, plus the connect-time error.

use mbr_auth_core::StoreError;
use sqlx::migrate::MigrateError;

/// Why a store could not be opened.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConnectError {
    /// The URL did not parse or the database could not be opened.
    #[error("sqlite connection failed")]
    Sqlx(#[from] sqlx::Error),
    /// A migration failed or the recorded history disagrees with the embedded set.
    #[error("sqlite migration failed")]
    Migrate(#[from] MigrateError),
    /// The temporary directory could not be created.
    #[error("temporary directory")]
    Io(#[from] std::io::Error),
}

/// Unique-key violations are `Conflict`; everything else means the store is unavailable.
pub(crate) fn map(e: sqlx::Error) -> StoreError {
    let unique = e
        .as_database_error()
        .is_some_and(sqlx::error::DatabaseError::is_unique_violation);
    if unique {
        StoreError::Conflict
    } else {
        StoreError::unavailable(e)
    }
}

/// A stored value that no longer matches the schema the crate expects.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct Corrupt(pub(crate) String);

pub(crate) fn corrupt(what: impl Into<String>) -> StoreError {
    StoreError::serialization(Corrupt(what.into()))
}

/// Count a `COUNT(*)`/`rows_affected` into the port's unsigned type.
pub(crate) fn count<T: TryFrom<i64>>(n: i64) -> Result<T, StoreError> {
    T::try_from(n).map_err(|_| corrupt(format!("negative or oversized count {n}")))
}

/// Build the `auth.store.<op>` span with the OpenTelemetry database attributes.
macro_rules! op_span {
    ($op:literal) => {
        ::tracing::debug_span!(
            concat!("auth.store.", $op),
            "db.system" = "sqlite",
            "db.operation" = $op
        )
    };
}
pub(crate) use op_span;
