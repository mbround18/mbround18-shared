//! One error type for HTTP APIs.
//!
//! [`ApiError`] renders to a stable JSON body in either the simple shape
//! (`{"error","code","requestId"}`) or RFC 9457 problem details, logs itself exactly once with
//! its request id and `error.kind`, and converts from the usual integration errors without
//! leaking internals to the client.
//!
//! ```rust
//! use mbr_errors::{ApiError, ErrorFormat};
//!
//! let rendered = ApiError::not_found("user_not_found", "no such user")
//!     .with_request_id("4f1c")
//!     .render();
//! assert_eq!(rendered.status.as_u16(), 404);
//! assert_eq!(rendered.body, r#"{"error":"no such user","code":"user_not_found","requestId":"4f1c"}"#);
//!
//! let problem = ApiError::not_found("user_not_found", "no such user")
//!     .format(ErrorFormat::Problem)
//!     .render();
//! assert_eq!(problem.content_type, "application/problem+json");
//! ```
//!
//! With feature `axum`, `ApiError` implements `IntoResponse`, so handlers return
//! `Result<T, ApiError>` and use `?` on `serde_json`, `sqlx`, `reqwest` and axum rejection errors:
//!
//! ```rust
//! # #[cfg(feature = "axum")] {
//! use axum::{Json, Router, routing::get};
//! use mbr_errors::ApiError;
//!
//! async fn parse(body: String) -> Result<Json<serde_json::Value>, ApiError> {
//!     let value: serde_json::Value = serde_json::from_str(&body)?; // 400 invalid_json
//!     if value.is_null() {
//!         return Err(ApiError::not_found("user_not_found", "no such user"));
//!     }
//!     Ok(Json(value))
//! }
//!
//! let _app: Router = Router::new().route("/parse", get(parse));
//! # }
//! ```
#![forbid(unsafe_code)]

mod convert;
mod error;
mod format;
mod render;
pub mod request_id;

#[cfg(feature = "axum")]
mod axum;
#[cfg(feature = "graphql")]
pub mod graphql;

pub use error::ApiError;
pub use format::{
    ErrorFormat, ProblemTypes, default_format, set_default_format, set_problem_types,
};
pub use render::Rendered;
pub use request_id::RequestId;
