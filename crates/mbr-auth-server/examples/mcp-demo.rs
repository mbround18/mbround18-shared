//! A demo MCP service on `http://localhost:8787/mcp` for trying real clients (quickstart §4).
//!
//! ```sh
//! cargo run -p mbr-auth-server --example mcp-demo --features mcp,graphql,mem,client-metadata
//! claude mcp add --transport http demo http://localhost:8787/mcp
//! ```
//!
//! Everyone who approves is `demo`: a real consent page first checks who is signed in.
#![allow(
    clippy::unused_self,
    clippy::unnecessary_wraps,
    clippy::needless_pass_by_value,
    reason = "tool signatures follow rmcp's macros"
)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use async_graphql::{EmptyMutation, EmptySubscription, Object, Schema};
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mbr_auth_server::graphql::ScopeGuard;
use mbr_auth_server::mcp::{McpApp, mcp_public, mcp_scopes};
use mbr_auth_server::{
    AuthorizationServer, Consent, ConsentRequest, Decision, GrantIdentity, MemGrantStore, ScopeSet,
};
use mbr_mcp_http::identity_from_context;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, ErrorData, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, tool, tool_handler, tool_router};
use url::Url;

const ORIGIN: &str = "http://localhost:8787";
const SUBJECT: &str = "demo";

// --- the MCP server -------------------------------------------------------------------------

#[derive(Clone)]
struct LoreDesk {
    router: ToolRouter<Self>,
    entries: Arc<Mutex<Vec<String>>>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Entry {
    /// The lore to record.
    text: String,
}

fn text(s: impl Into<String>) -> Result<CallToolResult, ErrorData> {
    Ok(CallToolResult::success(vec![ContentBlock::text(s.into())]))
}

#[tool_router]
impl LoreDesk {
    fn new(entries: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            router: Self::tool_router(),
            entries,
        }
    }

    #[tool(description = "Who is calling, and with which scopes", meta = mcp_public())]
    fn whoami(&self, ctx: RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
        match identity_from_context::<GrantIdentity>(&ctx) {
            Some(who) => text(format!(
                "{} via {} with {}",
                who.subject, who.client_name, who.scopes
            )),
            None => text("anonymous"),
        }
    }

    #[tool(description = "List the recorded lore", meta = mcp_scopes(["lore:read"]))]
    fn search_lore(&self) -> Result<CallToolResult, ErrorData> {
        let entries = self.entries.lock().map_or_default(|e| e.join("\n"));
        text(if entries.is_empty() {
            "no lore yet".into()
        } else {
            entries
        })
    }

    #[tool(description = "Record a piece of lore", meta = mcp_scopes(["lore:write"]))]
    fn write_lore(
        &self,
        Parameters(entry): Parameters<Entry>,
    ) -> Result<CallToolResult, ErrorData> {
        if let Ok(mut e) = self.entries.lock() {
            e.push(entry.text);
        }
        text("recorded")
    }
}

mbr_auth_server::tool_catalog!(LoreDesk);

#[allow(
    clippy::unused_async_trait_impl,
    reason = "tool_handler generates async fns that never await"
)]
#[tool_handler(router = self.router)]
impl ServerHandler for LoreDesk {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
}

// --- GraphQL --------------------------------------------------------------------------------

struct LoreQuery;

#[Object]
impl LoreQuery {
    async fn motd(&self) -> &str {
        "welcome to the lore desk"
    }

    #[graphql(guard = "ScopeGuard::new(\"lore:read\")")]
    async fn lore_count(&self, ctx: &async_graphql::Context<'_>) -> usize {
        ctx.data_unchecked::<Arc<Mutex<Vec<String>>>>()
            .lock()
            .map_or(0, |e| e.len())
    }
}

type LoreSchema = Schema<LoreQuery, EmptyMutation, EmptySubscription>;

async fn graphql(
    State(app): State<App>,
    who: Option<GrantIdentity>,
    Json(req): Json<async_graphql::Request>,
) -> Json<async_graphql::Response> {
    let mut req = req.data(Arc::clone(&app.entries));
    if let Some(who) = who {
        req = req.data(who);
    }
    Json(app.schema.execute(req).await)
}

// --- consent and grants pages ---------------------------------------------------------------

struct Page;

impl Consent for Page {
    fn start(&self, request: &ConsentRequest) -> Url {
        let Ok(mut url) = Url::parse(&format!("{ORIGIN}/consent")) else {
            unreachable!("a static URL")
        };
        url.query_pairs_mut().append_pair("req", &request.id);
        url
    }
}

#[derive(Clone)]
struct App {
    authz: Arc<AuthorizationServer>,
    schema: LoreSchema,
    entries: Arc<Mutex<Vec<String>>>,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// No framing, no caching: the consent page is the one place a click grants access.
fn page(body: String) -> Response {
    let mut r = Html(format!(
        "<!doctype html><meta charset=utf-8><title>Lore desk</title>\
         <body style=\"font-family:sans-serif;max-width:36rem;margin:2rem auto\">{body}</body>"
    ))
    .into_response();
    let h = r.headers_mut();
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("frame-ancestors 'none'"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

async fn consent_page(
    State(app): State<App>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(id) = q.get("req") else {
        return page("<p>Missing request.</p>".into());
    };
    let view = match app.authz.consent_view(id, Some(SUBJECT)).await {
        Ok(v) => v,
        Err(e) => return page(format!("<p>{}</p>", escape(&e.to_string()))),
    };
    let mut rows = String::new();
    for line in &view.scopes {
        let new = if line.already_granted {
            ""
        } else {
            " <strong>(new)</strong>"
        };
        let _ = write!(
            rows,
            "<p><label><input type=checkbox name=\"scope_{id}\" checked> <code>{id}</code>: {desc}{new}</label></p>",
            id = escape(&line.id),
            desc = escape(&line.description),
        );
    }
    page(format!(
        "<h1>Allow {name}?</h1><p><code>{host}</code> wants to use <code>{resource}</code> as <b>{SUBJECT}</b>.</p>\
         <form method=post action=/consent><input type=hidden name=req value=\"{req}\">{rows}\
         <button name=decision value=approve>Allow</button> <button name=decision value=deny>Deny</button></form>",
        name = escape(&view.client_name),
        host = escape(&view.client_host),
        resource = escape(view.resource.as_str()),
        req = escape(&view.id),
    ))
}

async fn consent_submit(
    State(app): State<App>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let Some(id) = form.get("req") else {
        return page("<p>Missing request.</p>".into());
    };
    let decision = if form.get("decision").map(String::as_str) == Some("approve") {
        let scopes: ScopeSet = form
            .keys()
            .filter_map(|k| k.strip_prefix("scope_"))
            .collect();
        Decision::Approve {
            subject: SUBJECT.into(),
            scopes: Some(scopes),
            extra: serde_json::Value::Null,
        }
    } else {
        Decision::Deny
    };
    match app.authz.decide(id, decision).await {
        Ok(back) => Redirect::to(back.as_str()).into_response(),
        Err(e) => page(format!("<p>{}</p>", escape(&e.to_string()))),
    }
}

async fn grants(State(app): State<App>) -> Response {
    let list = app.authz.grants_for(SUBJECT).await.unwrap_or_default();
    let mut rows = String::new();
    for g in &list {
        let _ = write!(
            rows,
            "<li>{name} — <code>{scopes}</code> <form method=post action=\"/grants/{id}/revoke\" style=display:inline>\
             <button>Revoke</button></form></li>",
            name = escape(&g.client_name),
            scopes = escape(&g.scopes.to_string()),
            id = escape(&g.grant_id),
        );
    }
    page(format!("<h1>Grants for {SUBJECT}</h1><ul>{rows}</ul>"))
}

async fn revoke(State(app): State<App>, Path(id): Path<String>) -> Response {
    let _ = app.authz.revoke_grant(&id).await;
    Redirect::to("/grants").into_response()
}

// --- wiring ---------------------------------------------------------------------------------

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let origin = Url::parse(ORIGIN)?;
    let authz = Arc::new(
        AuthorizationServer::builder(origin.clone(), origin.join("/mcp")?)
            .default_scope("lore:read", "Read the lore desk")
            .scope("lore:write", "Add to the lore desk")
            .includes(["lore:read"])
            .consent(Page)
            .store(MemGrantStore::new())
            .finish()?,
    );
    let entries = Arc::new(Mutex::new(Vec::new()));
    let tools = Arc::clone(&entries);
    let mcp = McpApp::builder(&authz)
        .server("/mcp", move || LoreDesk::new(Arc::clone(&tools)))
        .finish()?;

    let app = App {
        authz: Arc::clone(&authz),
        schema: Schema::new(LoreQuery, EmptyMutation, EmptySubscription),
        entries,
    };
    let pages = Router::new()
        .route("/graphql", post(graphql))
        .layer(authz.optional_bearer(&origin.join("/mcp")?))
        .route("/consent", get(consent_page).post(consent_submit))
        .route("/grants", get(grants))
        .route("/grants/{id}/revoke", post(revoke))
        .with_state(app);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:8787").await?;
    println!("MCP on {ORIGIN}/mcp, consent on {ORIGIN}/consent, grants on {ORIGIN}/grants");
    axum::serve(listener, mcp.merge(pages)).await?;
    Ok(())
}
