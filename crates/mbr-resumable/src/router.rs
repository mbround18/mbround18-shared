//! The HTTP protocol on Axum (feature `axum`): `contracts/resumable-http.md`.

use std::fmt;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{FromRequest, Path, Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use http::request::Parts;
use http::{StatusCode, header};
use http_body_util::{BodyExt as _, LengthLimitError, Limited};
use mbr_errors::{ApiError, ErrorFormat};

use crate::{ResumableError, StartRequest, Store, Uploads, codes};

/// Slack over the chunk size accepted in a `PUT` body before answering 413.
pub const BODY_SLACK: u64 = 64 << 10;
/// Header carrying the chunk's CRC-32 as 8 hex characters.
pub const X_CRC32: &str = "x-crc32";

type Authorize = dyn Fn(&Parts, &str) -> Result<(), ApiError> + Send + Sync;

/// Options for [`router_with`].
#[derive(Clone, Default)]
pub struct RouterOptions {
    authorize: Option<Arc<Authorize>>,
}

impl fmt::Debug for RouterOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RouterOptions")
            .field("authorize", &self.authorize.is_some())
            .finish()
    }
}

impl RouterOptions {
    /// Check every request against the upload's scope (from the body on `POST /`, from the
    /// stored upload otherwise). An `Err` is returned to the client as it is (as
    /// `application/problem+json`), typically `ApiError::forbidden(..)`. The default allows
    /// every scope; the app's own auth layer still applies.
    #[must_use]
    pub fn authorize<F>(mut self, f: F) -> Self
    where
        F: Fn(&Parts, &str) -> Result<(), ApiError> + Send + Sync + 'static,
    {
        self.authorize = Some(Arc::new(f));
        self
    }

    fn check(&self, parts: &Parts, scope: &str) -> Result<(), ApiError> {
        self.authorize.as_ref().map_or(Ok(()), |f| f(parts, scope))
    }
}

struct Shared<S> {
    uploads: Uploads<S>,
    options: RouterOptions,
}

/// The upload endpoints, to `nest` under any prefix:
/// `POST /`, `GET /{id}`, `PUT /{id}/chunks/{n}`, `POST /{id}/complete`. Every scope is allowed.
pub fn router<S: Store>(uploads: Uploads<S>) -> Router {
    router_with(uploads, RouterOptions::default())
}

/// [`router`] with [`RouterOptions`].
pub fn router_with<S: Store>(uploads: Uploads<S>, options: RouterOptions) -> Router {
    let shared = Arc::new(Shared { uploads, options });
    Router::new()
        .route("/", post(start::<S>))
        .route("/{id}", get(status::<S>))
        .route("/{id}/chunks/{n}", put(chunk::<S>))
        .route("/{id}/complete", post(complete::<S>))
        .with_state(shared)
}

/// An error answered as `application/problem+json`; boxed to keep handler results small.
struct Problem(Box<ApiError>);

impl From<ApiError> for Problem {
    fn from(e: ApiError) -> Self {
        Self(Box::new(e))
    }
}

impl From<ResumableError> for Problem {
    fn from(e: ResumableError) -> Self {
        ApiError::from(e).into()
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        self.0.format(ErrorFormat::Problem).into_response()
    }
}

type Answer = Result<Response, Problem>;

impl From<ResumableError> for ApiError {
    fn from(e: ResumableError) -> Self {
        match e {
            ResumableError::BadRequest(msg) => Self::bad_request(codes::INVALID, msg),
            ResumableError::NotFound => Self::not_found(codes::NOT_FOUND, "no such upload"),
            ResumableError::Store(_) => Self::new(
                StatusCode::BAD_GATEWAY,
                codes::STORE,
                "the upload store is unavailable",
            )
            .with_cause(e),
            ResumableError::Io(_) => Self::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::INTERNAL,
                "upload staging failed",
            )
            .with_cause(e),
        }
    }
}

type Shared_<S> = State<Arc<Shared<S>>>;

/// Look up the upload and check its scope.
async fn authorized<S: Store>(
    shared: &Shared<S>,
    parts: &Parts,
    id: &str,
) -> Result<crate::Manifest, Problem> {
    let m = shared.uploads.manifest(id).await?;
    shared.options.check(parts, m.scope())?;
    Ok(m)
}

async fn start<S: Store>(State(shared): Shared_<S>, req: Request) -> Answer {
    let (parts, body) = req.into_parts();
    let req = Request::from_parts(parts.clone(), body);
    let Json(start) = <Json<StartRequest> as FromRequest<()>>::from_request(req, &())
        .await
        .map_err(ApiError::from)?;
    shared.options.check(&parts, &start.scope)?;
    Ok(Json(shared.uploads.start(start).await?).into_response())
}

async fn status<S: Store>(
    State(shared): Shared_<S>,
    Path(id): Path<String>,
    req: Request,
) -> Answer {
    let (parts, _) = req.into_parts();
    authorized(&shared, &parts, &id).await?;
    Ok(Json(shared.uploads.status(&id).await?).into_response())
}

async fn complete<S: Store>(
    State(shared): Shared_<S>,
    Path(id): Path<String>,
    req: Request,
) -> Answer {
    let (parts, _) = req.into_parts();
    authorized(&shared, &parts, &id).await?;
    Ok(Json(shared.uploads.complete(&id).await?).into_response())
}

fn parse_crc(parts: &Parts) -> Result<u32, Problem> {
    let bad = || {
        Problem::from(ApiError::bad_request(
            codes::INVALID,
            "x-crc32 must be 8 hex characters",
        ))
    };
    let value = parts
        .headers
        .get(X_CRC32)
        .ok_or_else(bad)?
        .to_str()
        .map_err(|_| bad())?;
    if value.len() != 8 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad());
    }
    u32::from_str_radix(value, 16).map_err(|_| bad())
}

fn too_large(limit: u64) -> Problem {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        codes::TOO_LARGE,
        format!("chunk body is larger than {limit} bytes"),
    )
    .into()
}

async fn chunk<S: Store>(
    State(shared): Shared_<S>,
    Path((id, n)): Path<(String, String)>,
    req: Request,
) -> Answer {
    let (parts, body) = req.into_parts();
    let n = n.parse::<u32>().map_err(|_| {
        ApiError::bad_request(
            codes::INVALID,
            "chunk number must be a non-negative integer",
        )
    })?;
    let m = authorized(&shared, &parts, &id).await?;
    let limit = u64::from(m.chunk_size) + BODY_SLACK;
    let declared = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|len| len > limit) {
        return Err(too_large(limit));
    }
    let crc = parse_crc(&parts)?;
    let bytes = match Limited::new(body, usize::try_from(limit).unwrap_or(usize::MAX))
        .collect()
        .await
    {
        Ok(collected) => collected.to_bytes(),
        Err(e) if e.downcast_ref::<LengthLimitError>().is_some() => return Err(too_large(limit)),
        Err(e) => {
            return Err(
                ApiError::bad_request(codes::INVALID, "chunk body could not be read")
                    .with_cause(BodyError(e.to_string()))
                    .into(),
            );
        }
    };
    shared.uploads.put_chunk(&id, n, &bytes, crc).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug)]
struct BodyError(String);

impl fmt::Display for BodyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BodyError {}
