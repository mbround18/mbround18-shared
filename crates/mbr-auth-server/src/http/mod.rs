//! The OAuth router (feature `axum`, research R12): metadata, `/authorize`, `/token`,
//! `/register` and `/revoke`.

pub(crate) mod bearer;

pub use bearer::{AuthLayer, MissingIdentity};

use std::collections::HashMap;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{MethodRouter, get, post};
use secrecy::SecretString;
use url::Url;

pub use bearer::{Challenge, insufficient_scope_response};

use crate::error::AuthzError;
use crate::server::{
    AuthorizationServer, AuthorizeOutcome, AuthorizeParams, ClientRegistration, CodeExchange,
    RefreshRequest,
};

/// A response for an OAuth error from the token, registration or revocation endpoints.
#[must_use]
pub fn error_response(error: &AuthzError) -> Response {
    let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::BAD_REQUEST);
    if matches!(error, AuthzError::Store(_) | AuthzError::Config(_)) {
        tracing::error!(error = %error, "authorization server failure");
    }
    (status, no_store(), Json(error.body())).into_response()
}

const fn no_store() -> [(header::HeaderName, &'static str); 2] {
    [
        (header::CACHE_CONTROL, "no-store"),
        (header::PRAGMA, "no-cache"),
    ]
}

/// Parse `application/x-www-form-urlencoded` text; a repeated key is an error (RFC 6749 §3.1).
fn form(text: &[u8]) -> Result<HashMap<String, String>, AuthzError> {
    let mut map = HashMap::new();
    for (k, v) in url::form_urlencoded::parse(text) {
        if map.insert(k.into_owned(), v.into_owned()).is_some() {
            return Err(AuthzError::InvalidRequest("a parameter was repeated"));
        }
    }
    Ok(map)
}

async fn cors(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let preflight = req.method() == Method::OPTIONS;
    let mut res = if preflight {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    let h = res.headers_mut();
    h.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    if preflight {
        h.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        h.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("authorization, content-type, mcp-protocol-version"),
        );
        h.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("86400"),
        );
    }
    res
}

impl AuthorizationServer {
    /// The OAuth routes: metadata (RFC 8414 with the issuer path inserted, the `OpenID` alias,
    /// and RFC 9728 for each resource), and `<base>/authorize`, `/token`, `/register`,
    /// `/revoke`. Merge it into the app at the origin.
    pub fn router(&self) -> Router {
        let as_meta = get(|State(s): State<Self>| async move { Json(s.metadata()) });
        let base = self.base_path().to_owned();
        let mut open = Router::new()
            .route("/.well-known/oauth-authorization-server", as_meta.clone())
            .route("/.well-known/openid-configuration", as_meta.clone())
            .route("/.well-known/oauth-protected-resource", get(prm_root))
            .route(
                "/.well-known/oauth-protected-resource/{*path}",
                get(prm_path),
            )
            .route(&format!("{base}/token"), post(token))
            .route(&format!("{base}/register"), post(register))
            .route(&format!("{base}/revoke"), post(revoke));
        let issuer_path = self.issuer_path().to_owned();
        if !issuer_path.is_empty() {
            open = open
                .route(
                    &format!("/.well-known/oauth-authorization-server{issuer_path}"),
                    as_meta.clone(),
                )
                .route(
                    &format!("/.well-known/openid-configuration{issuer_path}"),
                    as_meta,
                );
        }
        let open = open.layer(axum::middleware::from_fn(cors));
        Router::new()
            .route(&format!("{base}/authorize"), get(authorize))
            .merge(open)
            .with_state(self.clone())
    }

    /// The RFC 9728 document for `resource`, for `mbr_mcp_http::Layers.metadata`.
    pub fn protected_resource_route(&self, resource: &Url) -> MethodRouter {
        let doc = self.protected_resource_metadata(resource);
        get(move || {
            let doc = doc.clone();
            async move {
                doc.map_or_else(
                    || StatusCode::NOT_FOUND.into_response(),
                    |d| ([(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")], Json(d)).into_response(),
                )
            }
        })
    }
}

async fn prm_root(State(s): State<AuthorizationServer>) -> Response {
    prm(&s, "")
}

async fn prm_path(State(s): State<AuthorizationServer>, Path(path): Path<String>) -> Response {
    prm(&s, &format!("/{path}"))
}

fn prm(s: &AuthorizationServer, path: &str) -> Response {
    s.resource_for_metadata_path(path)
        .and_then(|r| s.protected_resource_metadata(&r))
        .map_or_else(
            || StatusCode::NOT_FOUND.into_response(),
            |d| Json(d).into_response(),
        )
}

async fn authorize(State(s): State<AuthorizationServer>, RawQuery(query): RawQuery) -> Response {
    let outcome = match form(query.unwrap_or_default().as_bytes()) {
        Ok(mut q) => {
            let p = AuthorizeParams {
                response_type: q.remove("response_type"),
                client_id: q.remove("client_id"),
                redirect_uri: q.remove("redirect_uri"),
                scope: q.remove("scope"),
                state: q.remove("state"),
                code_challenge: q.remove("code_challenge"),
                code_challenge_method: q.remove("code_challenge_method"),
                resource: q.remove("resource"),
            };
            s.authorize(p).await
        }
        Err(error) => AuthorizeOutcome::ShowError { error, page: None },
    };
    match outcome {
        AuthorizeOutcome::Consent(url) | AuthorizeOutcome::RedirectError(url) => {
            Redirect::to(url.as_str()).into_response()
        }
        AuthorizeOutcome::ShowError {
            page: Some(page), ..
        } => Redirect::to(page.as_str()).into_response(),
        AuthorizeOutcome::ShowError { error, page: None } => (
            StatusCode::BAD_REQUEST,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            format!("This sign-in request can't be completed: {error}.\n"),
        )
            .into_response(),
    }
}

async fn token(State(s): State<AuthorizationServer>, body: Bytes) -> Response {
    let result = async {
        let mut f = form(&body)?;
        let mut take = |k: &'static str| {
            f.remove(k)
                .filter(|v| !v.is_empty())
                .ok_or(AuthzError::InvalidRequest(k))
        };
        let grant_type = take("grant_type")?;
        let client_id = take("client_id")?;
        match grant_type.as_str() {
            "authorization_code" => {
                let mut req = CodeExchange::new(
                    SecretString::from(take("code")?),
                    client_id,
                    take("redirect_uri")?,
                    SecretString::from(take("code_verifier")?),
                );
                req.resource = take("resource").ok();
                s.exchange_code(req).await
            }
            "refresh_token" => {
                let mut req =
                    RefreshRequest::new(SecretString::from(take("refresh_token")?), client_id);
                req.scope = take("scope").ok();
                req.resource = take("resource").ok();
                s.refresh(req).await
            }
            _ => Err(AuthzError::UnsupportedGrantType),
        }
    }
    .await;
    match result {
        Ok(tokens) => (StatusCode::OK, no_store(), Json(tokens.to_json())).into_response(),
        Err(e) => error_response(&e),
    }
}

async fn register(State(s): State<AuthorizationServer>, body: Bytes) -> Response {
    let Ok(request) = serde_json::from_slice::<ClientRegistration>(&body) else {
        return error_response(&AuthzError::InvalidClientMetadata(
            "the body is not a registration request",
        ));
    };
    match s.register(request).await {
        Ok(client) => (
            StatusCode::CREATED,
            no_store(),
            Json(serde_json::json!({
                "client_id": client.id,
                "client_id_issued_at": client.created_at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                "client_name": client.name,
                "redirect_uris": client.redirect_uris.iter().map(Url::as_str).collect::<Vec<_>>(),
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            })),
        )
            .into_response(),
        Err(e) => error_response(&e),
    }
}

async fn revoke(State(s): State<AuthorizationServer>, body: Bytes) -> Response {
    let token = match form(&body) {
        Ok(mut f) => match f.remove("token").filter(|t| !t.is_empty()) {
            Some(t) => SecretString::from(t),
            None => return error_response(&AuthzError::InvalidRequest("token is required")),
        },
        Err(e) => return error_response(&e),
    };
    match s.revoke_token(&token).await {
        Ok(()) => StatusCode::OK.into_response(),
        Err(e) => error_response(&e),
    }
}
