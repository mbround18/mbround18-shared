//! `From` conversions into [`crate::ApiError`]; see `contracts/api-error-json.md`.

mod serde_json;

#[cfg(feature = "reqwest")]
mod reqwest;
#[cfg(feature = "sqlx")]
mod sqlx;
