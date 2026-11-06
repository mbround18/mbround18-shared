use crate::ApiError;

impl From<sqlx::Error> for ApiError {
    /// `RowNotFound` → 404 `not_found`; everything else is internal.
    fn from(err: sqlx::Error) -> Self {
        match err {
            sqlx::Error::RowNotFound => Self::not_found("not_found", "not found"),
            other => Self::internal(other),
        }
    }
}
