//! Feature-gated `From` conversions per the table in `contracts/api-error-json.md`.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

#[cfg(feature = "sqlx")]
mod sqlx_conv {
    use mbr_errors::ApiError;

    #[test]
    fn row_not_found_and_other() {
        let err: ApiError = sqlx::Error::RowNotFound.into();
        assert_eq!((err.status().as_u16(), err.code()), (404, "not_found"));
        assert_eq!(err.message(), "not found");
        let err: ApiError = sqlx::Error::PoolTimedOut.into();
        assert_eq!((err.status().as_u16(), err.code()), (500, "internal"));
        assert!(!err.render().body.contains("pool"));
    }
}

#[cfg(feature = "reqwest")]
mod reqwest_conv {
    use std::time::Duration;

    use axum::Router;
    use axum::routing::get;
    use mbr_errors::ApiError;
    use mbr_testkit_http::spawn;

    #[tokio::test]
    async fn timeout_and_connect() {
        let app = Router::new().route(
            "/slow",
            get(|| async {
                std::future::pending::<()>().await;
                "never"
            }),
        );
        let handle = spawn(app).await;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(10))
            .build()
            .unwrap();
        let err: ApiError = client
            .get(handle.url("/slow"))
            .send()
            .await
            .unwrap_err()
            .into();
        assert_eq!(
            (err.status().as_u16(), err.code()),
            (504, "upstream_timeout")
        );
        assert_eq!(err.message(), "upstream timed out");
        let addr = handle.addr;
        drop(handle);
        tokio::task::yield_now().await;

        let err: ApiError = reqwest::get(format!("http://{addr}/x"))
            .await
            .unwrap_err()
            .into();
        assert_eq!(
            (err.status().as_u16(), err.code()),
            (502, "upstream_unavailable")
        );
        assert!(!err.render().body.contains(&addr.to_string()));
    }
}

#[cfg(feature = "axum")]
mod axum_conv {
    use axum::Router;
    use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
    use axum::extract::{Json, Path, Query};
    use axum::routing::{get, post};
    use http::StatusCode;
    use mbr_errors::ApiError;
    use mbr_testkit_http::{RequestBuilderExt as _, get_json, request, send};
    use serde_json::Value;

    #[derive(serde::Deserialize)]
    struct Q {
        n: u32,
    }

    fn app() -> Router {
        Router::new()
            .route(
                "/json",
                post(|body: Result<Json<Value>, JsonRejection>| async move {
                    let Json(v) = body?;
                    Ok::<_, ApiError>(Json(v))
                }),
            )
            .route(
                "/path/{id}",
                get(|id: Result<Path<u32>, PathRejection>| async move {
                    let Path(id) = id?;
                    Ok::<_, ApiError>(id.to_string())
                }),
            )
            .route(
                "/query",
                get(|q: Result<Query<Q>, QueryRejection>| async move {
                    let Query(q) = q?;
                    Ok::<_, ApiError>(q.n.to_string())
                }),
            )
    }

    #[tokio::test]
    async fn rejections() {
        let req = request("POST", "/json")
            .header("content-type", "application/json")
            .body(axum::body::Body::from("{not json"))
            .unwrap();
        let (status, body): (StatusCode, Value) = send(&app(), req).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "invalid_json");

        let req = request("POST", "/json")
            .header("content-type", "text/plain")
            .body(axum::body::Body::from("x"))
            .unwrap();
        let (status, body): (StatusCode, Value) = send(&app(), req).await;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(body["code"], "unsupported_media_type");

        let (status, body): (StatusCode, Value) = get_json(&app(), "/path/abc").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "invalid_path");

        let (status, body): (StatusCode, Value) = get_json(&app(), "/query?n=abc").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "invalid_query");

        let (status, _): (StatusCode, Value) = send(
            &app(),
            request("POST", "/json").json(&serde_json::json!({"a": 1})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let _ = request("GET", "/x").empty();
    }
}
