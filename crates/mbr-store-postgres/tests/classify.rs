//! T020: every row of `contracts/error-classification.md` for `sqlx::Error`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::borrow::Cow;
use std::error::Error as StdError;
use std::fmt;

use http::StatusCode;
use mbr_errors::ApiError;
use mbr_store_postgres::{StoreError, classify};
use sqlx::error::{DatabaseError, ErrorKind};
use sqlx::migrate::MigrateError;

#[derive(Debug)]
struct FakeDbError {
    code: Option<&'static str>,
    kind: ErrorKind,
    constraint: Option<&'static str>,
}

impl fmt::Display for FakeDbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fake db error {:?}", self.code)
    }
}

impl StdError for FakeDbError {}

impl DatabaseError for FakeDbError {
    fn message(&self) -> &'static str {
        "fake"
    }
    fn code(&self) -> Option<Cow<'_, str>> {
        self.code.map(Cow::Borrowed)
    }
    fn as_error(&self) -> &(dyn StdError + Send + Sync + 'static) {
        self
    }
    fn as_error_mut(&mut self) -> &mut (dyn StdError + Send + Sync + 'static) {
        self
    }
    fn into_error(self: Box<Self>) -> Box<dyn StdError + Send + Sync + 'static> {
        self
    }
    fn constraint(&self) -> Option<&str> {
        self.constraint
    }
    fn kind(&self) -> ErrorKind {
        match self.kind {
            ErrorKind::UniqueViolation => ErrorKind::UniqueViolation,
            ErrorKind::ForeignKeyViolation => ErrorKind::ForeignKeyViolation,
            ErrorKind::NotNullViolation => ErrorKind::NotNullViolation,
            ErrorKind::CheckViolation => ErrorKind::CheckViolation,
            ErrorKind::ExclusionViolation => ErrorKind::ExclusionViolation,
            _ => ErrorKind::Other,
        }
    }
}

fn db(code: &'static str, kind: ErrorKind, constraint: Option<&'static str>) -> sqlx::Error {
    sqlx::Error::Database(Box::new(FakeDbError {
        code: Some(code),
        kind,
        constraint,
    }))
}

fn api(e: StoreError) -> (StatusCode, String) {
    let a = ApiError::from(e);
    (a.status(), a.code().to_owned())
}

#[test]
fn unique_and_fk_violations_are_conflicts_with_constraint() {
    for (code, kind) in [
        ("23505", ErrorKind::UniqueViolation),
        ("23503", ErrorKind::ForeignKeyViolation),
    ] {
        let e = classify(db(code, kind, Some("users_email_key")));
        match &e {
            StoreError::Conflict { constraint } => {
                assert_eq!(constraint.as_deref(), Some("users_email_key"));
            }
            other => panic!("{code}: {other:?}"),
        }
        assert!(!e.is_retryable());
        assert_eq!(api(e), (StatusCode::CONFLICT, "conflict".into()));
    }
}

#[test]
fn serialization_and_deadlock_are_retryable() {
    for code in ["40001", "40P01"] {
        let e = classify(db(code, ErrorKind::Other, None));
        assert!(
            matches!(&e, StoreError::Unavailable(w) if w == "serialization"),
            "{e:?}"
        );
        assert!(e.is_retryable());
        assert_eq!(
            api(e),
            (StatusCode::SERVICE_UNAVAILABLE, "unavailable".into())
        );
    }
}

#[test]
fn connection_class_and_shutdown_codes_are_unavailable() {
    for code in [
        "08000", "08006", "53300", "57P01", "57P02", "57P03", "57014",
    ] {
        let e = classify(db(code, ErrorKind::Other, None));
        assert!(
            matches!(&e, StoreError::Unavailable(w) if w == code),
            "{code}: {e:?}"
        );
        assert!(e.is_retryable());
    }
}

#[test]
fn unmapped_sqlstates_stay_other() {
    for code in ["23502", "23514", "22P02", "42P01"] {
        let e = classify(db(code, ErrorKind::Other, None));
        assert!(matches!(e, StoreError::Other(_)), "{code}: {e:?}");
        assert!(!e.is_retryable());
        assert_eq!(
            api(e),
            (StatusCode::INTERNAL_SERVER_ERROR, "internal".into())
        );
    }
    // not_null is reported with its own kind but is still a programming error → 500
    let e = classify(db("23502", ErrorKind::NotNullViolation, Some("c")));
    assert!(matches!(e, StoreError::Other(_)));
}

#[test]
fn row_not_found_is_not_found() {
    let e = classify(sqlx::Error::RowNotFound);
    assert!(matches!(e, StoreError::NotFound));
    assert_eq!(api(e), (StatusCode::NOT_FOUND, "not_found".into()));
}

#[test]
fn pool_and_transport_failures_are_unavailable() {
    let cases: [(sqlx::Error, &str); 6] = [
        (sqlx::Error::PoolTimedOut, "pool_timeout"),
        (sqlx::Error::PoolClosed, "pool_closed"),
        (sqlx::Error::Io(std::io::Error::other("boom")), "io"),
        (sqlx::Error::Tls("handshake".into()), "tls"),
        (sqlx::Error::Protocol("bad frame".into()), "protocol"),
        (sqlx::Error::WorkerCrashed, "worker"),
    ];
    for (err, why) in cases {
        let e = classify(err);
        assert!(
            matches!(&e, StoreError::Unavailable(w) if w == why),
            "{why}: {e:?}"
        );
        assert!(e.is_retryable());
    }
}

#[test]
fn version_mismatch_is_migration_drift() {
    let e = classify(sqlx::Error::Migrate(Box::new(
        MigrateError::VersionMismatch(7),
    )));
    assert!(
        matches!(e, StoreError::MigrationDrift { version: 7 }),
        "{e:?}"
    );
    assert_eq!(
        api(e),
        (StatusCode::INTERNAL_SERVER_ERROR, "internal".into())
    );
    let other = classify(sqlx::Error::Migrate(Box::new(
        MigrateError::VersionMissing(3),
    )));
    assert!(matches!(other, StoreError::Other(_)));
    let nested = classify(sqlx::Error::Migrate(Box::new(
        MigrateError::ExecuteMigration(db("23505", ErrorKind::UniqueViolation, None), 2),
    )));
    assert!(matches!(nested, StoreError::Conflict { .. }));
}

#[test]
fn configuration_errors_drop_the_source_text() {
    let e = classify(sqlx::Error::Configuration(
        "postgres://user:hunter2@db.internal/x is bad".into(),
    ));
    assert!(matches!(e, StoreError::Config(_)));
    let text = e.to_string();
    assert!(!text.contains("hunter2"), "{text}");
    assert_eq!(text, "store configuration: invalid database configuration");
}

#[test]
fn decode_errors_stay_other() {
    let e = classify(sqlx::Error::ColumnNotFound("name".into()));
    assert!(matches!(e, StoreError::Other(_)));
    let e = classify(sqlx::Error::TypeNotFound {
        type_name: "citext".into(),
    });
    assert!(matches!(e, StoreError::Other(_)));
}

#[test]
fn database_error_without_code_is_other() {
    let e = classify(sqlx::Error::Database(Box::new(FakeDbError {
        code: None,
        kind: ErrorKind::Other,
        constraint: None,
    })));
    assert!(matches!(e, StoreError::Other(_)));
}

#[cfg(feature = "sqlite")]
#[test]
fn sqlite_extended_codes() {
    for code in ["2067", "1555", "787"] {
        let e = classify(db(code, ErrorKind::Other, None));
        assert!(matches!(e, StoreError::Conflict { .. }), "{code}: {e:?}");
    }
    for (code, why) in [("5", "busy"), ("6", "locked")] {
        let e = classify(db(code, ErrorKind::Other, None));
        assert!(
            matches!(&e, StoreError::Unavailable(w) if w == why),
            "{code}: {e:?}"
        );
    }
}
