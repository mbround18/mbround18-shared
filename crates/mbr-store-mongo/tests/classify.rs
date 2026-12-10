//! T068: driver errors → `StoreError` → HTTP.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use http::StatusCode;
use mbr_errors::ApiError;
use mbr_store_mongo::bson::{Document, doc};
use mbr_store_mongo::mongodb::error::{CommandError, Error, ErrorKind, WriteError, WriteFailure};
use mbr_store_mongo::{StoreError, classify};

const DUP_MSG: &str =
    "E11000 duplicate key error collection: app.users index: email_1 dup key: { email: \"a@b\" }";

fn write_error(code: i32, msg: &str) -> Error {
    let we: WriteError = mbr_store_mongo::bson::deserialize_from_document(
        doc! { "code": code, "codeName": "X", "errmsg": msg },
    )
    .unwrap();
    Error::from(ErrorKind::Write(WriteFailure::WriteError(we)))
}

fn command_error(code: i32, msg: &str) -> Error {
    let ce: CommandError = mbr_store_mongo::bson::deserialize_from_document(
        doc! { "code": code, "codeName": "X", "errmsg": msg },
    )
    .unwrap();
    Error::from(ErrorKind::Command(ce))
}

fn api(e: StoreError) -> (StatusCode, String) {
    let a = ApiError::from(e);
    (a.status(), a.code().to_owned())
}

#[test]
fn duplicate_key_is_conflict_with_index_name() {
    let e = classify(write_error(11000, DUP_MSG));
    assert!(
        matches!(&e, StoreError::Conflict { constraint: Some(c) } if c == "email_1"),
        "{e:?}"
    );
    assert_eq!(e.code(), "conflict");
    assert!(!e.is_retryable());
    assert_eq!(api(e), (StatusCode::CONFLICT, "conflict".to_owned()));

    let e = classify(command_error(
        11000,
        "E11000 duplicate key error collection: a.b index: _id_ dup key",
    ));
    assert!(
        matches!(&e, StoreError::Conflict { constraint: Some(c) } if c == "_id_"),
        "{e:?}"
    );

    let e = classify(write_error(11000, "duplicate without index name"));
    assert!(
        matches!(e, StoreError::Conflict { constraint: None }),
        "{e:?}"
    );
}

#[test]
fn other_write_errors_are_internal() {
    let e = classify(write_error(121, "Document failed validation"));
    assert!(matches!(e, StoreError::Other(_)), "{e:?}");
    assert_eq!(
        api(e),
        (StatusCode::INTERNAL_SERVER_ERROR, "internal".to_owned())
    );
}

/// The driver's struct-like `ErrorKind` variants are `#[non_exhaustive]`, so a real
/// `ServerSelection` error comes from a client nobody answers.
async fn server_selection_error() -> Error {
    use mbr_store_mongo::mongodb::Client;
    use mbr_store_mongo::mongodb::options::ClientOptions;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let mut opts = ClientOptions::parse(format!("mongodb://127.0.0.1:{port}/x"))
        .await
        .unwrap();
    opts.server_selection_timeout = Some(std::time::Duration::from_millis(200));
    let client = Client::with_options(opts).unwrap();
    let err = client
        .database("x")
        .run_command(doc! { "ping": 1 })
        .await
        .unwrap_err();
    assert!(
        matches!(*err.kind, ErrorKind::ServerSelection { .. }),
        "{err:?}"
    );
    err
}

#[tokio::test]
async fn transport_errors_are_unavailable_and_retryable() {
    let cases: Vec<Error> = vec![
        server_selection_error().await,
        Error::from(std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "refused",
        )),
        // Codes the driver marks retryable: InterruptedAtShutdown, NotWritablePrimary.
        command_error(11600, "interrupted at shutdown"),
        command_error(10107, "not primary"),
    ];
    for err in cases {
        let desc = format!("{err:?}");
        let e = classify(err);
        assert!(matches!(e, StoreError::Unavailable(_)), "{desc}: {e:?}");
        assert!(e.is_retryable(), "{desc}");
        assert_eq!(e.code(), "unavailable");
        assert_eq!(
            api(e),
            (StatusCode::SERVICE_UNAVAILABLE, "unavailable".to_owned())
        );
    }
}

#[tokio::test]
async fn configuration_errors_are_config_with_fixed_text() {
    use mbr_store_mongo::mongodb::options::ClientOptions;
    let invalid_argument = ClientOptions::parse("mongodb://u:hunter2@h/x?retryWrites=maybe")
        .await
        .unwrap_err();
    assert!(
        matches!(*invalid_argument.kind, ErrorKind::InvalidArgument { .. }),
        "{invalid_argument:?}"
    );
    let cases: Vec<(Error, &str)> = vec![
        (
            command_error(18, "Authentication failed."),
            "mongodb authentication failed",
        ),
        (
            command_error(13, "not authorized on app"),
            "mongodb authentication failed",
        ),
        (invalid_argument, "invalid mongodb argument"),
        (
            command_error(
                85,
                "Index with name: a_1 already exists with different options",
            ),
            "index definition conflicts with an existing index of the same name",
        ),
    ];
    for (err, expect) in cases {
        let e = classify(err);
        match &e {
            StoreError::Config(m) => {
                assert_eq!(m, expect);
                assert!(!m.contains("hunter2"));
            }
            other => panic!("expected Config, got {other:?}"),
        }
        assert_eq!(
            api(e),
            (StatusCode::INTERNAL_SERVER_ERROR, "internal".to_owned())
        );
    }
}

#[test]
fn unknown_kinds_are_internal_without_leaking() {
    let e = classify(Error::custom("boom"));
    assert!(matches!(e, StoreError::Other(_)), "{e:?}");
    let (status, code) = api(e);
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::INTERNAL_SERVER_ERROR, "internal")
    );
}

#[test]
fn write_error_details_are_not_needed() {
    // A server error document with `errInfo` still deserialises into the driver type we classify.
    let d: Document =
        doc! { "code": 11000, "errmsg": DUP_MSG, "errInfo": { "keyPattern": { "email": 1 } } };
    let we: WriteError = mbr_store_mongo::bson::deserialize_from_document(d).unwrap();
    assert!(matches!(
        classify(Error::from(ErrorKind::Write(WriteFailure::WriteError(we)))),
        StoreError::Conflict { .. }
    ));
}
