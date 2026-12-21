//! The HTTP step-up check (research R14): a `tools/call` needing scopes the token lacks gets
//! 403 `insufficient_scope`, which is what makes a client ask the person for more.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use super::scopes::ToolScopes;
use crate::model::GrantIdentity;
use crate::scopes::ScopeSet;
use crate::server::AuthorizationServer;

#[derive(Clone)]
pub(crate) struct StepUp {
    pub(crate) scopes: Arc<ToolScopes>,
    pub(crate) body_limit: usize,
}

fn tool_name(m: &Value) -> Option<&str> {
    if m.get("method")?.as_str()? != "tools/call" {
        return None;
    }
    m.get("params")?.get("name")?.as_str()
}

fn calls(message: &Value) -> Vec<&str> {
    match message {
        Value::Array(items) => items.iter().filter_map(tool_name).collect(),
        other => tool_name(other).into_iter().collect(),
    }
}

impl StepUp {
    /// Read the body (up to the limit), judge every `tools/call` in it as a whole, and hand the
    /// request on unchanged, or answer 403.
    pub(crate) async fn check(
        &self,
        authz: &AuthorizationServer,
        who: &GrantIdentity,
        req: Request,
    ) -> Result<Request, Response> {
        if req.method() != Method::POST {
            return Ok(req);
        }
        let (parts, body) = req.into_parts();
        let Ok(bytes) = axum::body::to_bytes(body, self.body_limit).await else {
            return Err(StatusCode::PAYLOAD_TOO_LARGE.into_response());
        };
        if let Ok(message) = serde_json::from_slice::<Value>(&bytes) {
            let mut needed = ScopeSet::new();
            for tool in calls(&message) {
                if let Err(missing) = self.scopes.check(tool, Some(who)) {
                    needed = needed.union(&missing);
                }
            }
            if !needed.is_empty() {
                crate::metrics::add("mbr_authz.scope_denials", &[("surface", "mcp_http")]);
                tracing::debug!(
                    surface = "mcp_http",
                    outcome = "denied",
                    "authz.scope_check"
                );
                return Err(crate::http::insufficient_scope_response(
                    authz, who, &needed,
                ));
            }
        }
        Ok(Request::from_parts(parts, Body::from(bytes)))
    }
}
