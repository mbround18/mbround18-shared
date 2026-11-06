//! `Presign` contract rows.

use std::future::Future;
use std::time::Duration;

use mbr_blob_core::{
    BlobError, BlobKey, BlobStore, Body, Presign, PutOptions, UploadConstraints, scrub_url,
};

fn key(s: &str) -> BlobKey {
    BlobKey::new(s).unwrap_or_else(|e| panic!("test key {s:?}: {e}"))
}

fn has_expiry(url: &url::Url) -> bool {
    url.query_pairs().any(|(k, _)| {
        k.eq_ignore_ascii_case("x-amz-expires") || k == "exp" || k == "expires" || k == "se"
    })
}

/// Run every row against fresh stores from `factory`.
pub async fn presign_suite<S, F, Fut>(factory: F)
where
    S: BlobStore + Presign,
    F: Fn() -> Fut,
    Fut: Future<Output = S>,
{
    presign_get_url_has_expiry(&factory().await).await;
    presign_put_then_head(&factory().await).await;
    error_does_not_leak_signature(&factory().await).await;
}

/// A download URL carries an expiry parameter; TTLs of zero or over 7 days are `Config` errors.
pub async fn presign_get_url_has_expiry<S: BlobStore + Presign>(store: &S) {
    let k = key("signed/get.txt");
    store
        .put(&k, Body::from("x"), PutOptions::default())
        .await
        .expect("put");
    let url = store
        .presign_get(&k, Duration::from_secs(300))
        .await
        .expect("presign_get");
    assert!(
        url.query().is_some(),
        "presigned URL for {} has no query",
        url.path()
    );
    assert!(
        has_expiry(&url),
        "presigned URL for {} has no expiry parameter",
        url.path()
    );
    let err = store
        .presign_get(&k, Duration::ZERO)
        .await
        .expect_err("zero ttl");
    assert!(matches!(err, BlobError::Config(_)), "got {err:?}");
    let err = store
        .presign_get(&k, Duration::from_hours(7 * 24 + 1))
        .await
        .expect_err("8 day ttl");
    assert!(matches!(err, BlobError::Config(_)), "got {err:?}");
}

/// An upload ticket is a PUT with the constrained content type; the object is then visible
/// through `head` once uploaded (the suite uploads through the store; the S3 test performs the
/// real HTTP PUT).
pub async fn presign_put_then_head<S: BlobStore + Presign>(store: &S) {
    let k = key("signed/put.txt");
    let ticket = store
        .upload_ticket(
            &k,
            Duration::from_secs(60),
            UploadConstraints {
                max_size: Some(1024),
                content_type: Some("text/plain".into()),
            },
        )
        .await
        .expect("upload_ticket");
    assert_eq!(ticket.method, "PUT");
    assert!(ticket.url.query().is_some());
    assert!(
        ticket
            .headers
            .iter()
            .any(|(h, v)| h.eq_ignore_ascii_case("content-type") && v == "text/plain"),
        "ticket headers {:?} lack content-type",
        ticket.headers
    );
    assert_eq!(ticket.constraints.max_size, Some(1024));
    let plain = store
        .presign_put(&k, Duration::from_secs(60), &PutOptions::default())
        .await
        .expect("presign_put");
    assert!(has_expiry(&plain));
    store
        .put(
            &k,
            Body::from("uploaded"),
            PutOptions::default().content_type("text/plain"),
        )
        .await
        .expect("put");
    let head = store.head(&k).await.expect("head").expect("present");
    assert_eq!(head.size, 8);
}

/// Neither errors nor `scrub_url` expose the signature of a presigned URL.
pub async fn error_does_not_leak_signature<S: BlobStore + Presign>(store: &S) {
    let k = key("signed/leak.txt");
    let url = store
        .presign_get(&k, Duration::from_secs(60))
        .await
        .expect("presign_get");
    let scrubbed = scrub_url(&url);
    assert!(
        !scrubbed.contains('?'),
        "scrubbed url kept the query: {scrubbed}"
    );
    assert!(!scrubbed.contains("Signature"), "{scrubbed}");
    for ttl in [Duration::ZERO, Duration::from_hours(24 * 30)] {
        let err = store.presign_get(&k, ttl).await.expect_err("bad ttl");
        for rendered in [format!("{err}"), format!("{err:?}")] {
            assert!(!rendered.contains("X-Amz-Signature"), "{rendered}");
            assert!(!rendered.contains("Signature="), "{rendered}");
            assert!(!rendered.contains("sig="), "{rendered}");
        }
    }
}
