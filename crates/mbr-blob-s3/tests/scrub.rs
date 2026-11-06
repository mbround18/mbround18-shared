//! T042/T047: errors never carry presigned query strings.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_blob_core::BlobError;
use mbr_blob_s3::{classify, scrub_text};

#[test]
fn scrub_text_cuts_query_strings_everywhere() {
    let text = "Generic S3 error: Error after 2 retries in 1.2s, max_retries:2, retry_timeout:180s, \
                source: error sending request for url (http://127.0.0.1:9000/mbr-test/k?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=ak%2F20250101%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Signature=0123abcd)";
    let out = scrub_text(text);
    assert!(!out.contains("X-Amz-Signature"), "{out}");
    assert!(!out.contains("0123abcd"), "{out}");
    assert!(!out.contains("X-Amz-Credential"), "{out}");
    assert!(out.contains("http://127.0.0.1:9000/mbr-test/k"), "{out}");
    assert!(out.contains("Error after 2 retries"), "{out}");
}

#[test]
fn classify_maps_object_store_errors() {
    let path = object_store::path::Path::from("a/b");
    assert!(matches!(
        classify(object_store::Error::NotFound {
            path: path.to_string(),
            source: "gone".into(),
        }),
        BlobError::NotFound
    ));
    assert!(matches!(
        classify(object_store::Error::AlreadyExists {
            path: path.to_string(),
            source: "exists".into(),
        }),
        BlobError::AlreadyExists
    ));
    assert!(matches!(
        classify(object_store::Error::Precondition {
            path: path.to_string(),
            source: "etag".into(),
        }),
        BlobError::AlreadyExists
    ));
    assert!(matches!(
        classify(object_store::Error::NotImplemented {
            operation: "cors".to_owned(),
            implementer: "S3".to_owned(),
        }),
        BlobError::Unsupported(_)
    ));

    let generic = |msg: &str| object_store::Error::Generic {
        store: "S3",
        source: msg.to_owned().into(),
    };
    assert!(matches!(
        classify(generic(
            "Server returned non-2xx status code: 403 Forbidden: <Code>SignatureDoesNotMatch</Code>"
        )),
        BlobError::Config(_)
    ));
    assert!(matches!(
        classify(generic(
            "Server returned non-2xx status code: 503 Slow Down: "
        )),
        BlobError::Unavailable(_)
    ));
    assert!(matches!(
        classify(generic(
            "Server returned non-2xx status code: 404 Not Found: <Code>NoSuchBucket</Code>"
        )),
        BlobError::Config(_)
    ));
    assert!(matches!(
        classify(generic(
            "error sending request for url (http://x/y?X-Amz-Signature=s): connection refused"
        )),
        BlobError::Unavailable(_)
    ));
    let other = classify(generic(
        "Server returned non-2xx status code: 418 Teapot: see http://x/y?X-Amz-Signature=secret",
    ));
    assert!(matches!(other, BlobError::Other(_)), "{other}");
    assert!(!other.to_string().contains("secret"), "{other}");
}
