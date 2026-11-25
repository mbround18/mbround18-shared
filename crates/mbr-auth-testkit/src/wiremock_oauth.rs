//! GitHub- and Discord-shaped HTTP endpoints over a [`FakeProvider`], for the `mbr-auth-oauth`
//! adapters.
//!
//! `start_oauth(&fake, flavor)` mounts, on a fresh `wiremock` server:
//!
//! | Flavor | Path | Behaviour |
//! |---|---|---|
//! | GitHub | `GET /login/oauth/authorize` | binds `state`/`code_challenge`, stages a code, 302s back |
//! | GitHub | `POST /login/oauth/access_token` | `authorization_code` grant; checks `code_verifier`; no refresh token |
//! | GitHub | `GET /user` | the staged claims as a GitHub user (`id`, `login`, `name`, `email`, extras) |
//! | GitHub | `GET /user/emails` | `emails` claim verbatim, else one primary verified `email` |
//! | GitHub | `GET /user/orgs` | `orgs` claim (array of logins) as `[{login}]` |
//! | GitHub | `GET /user/teams` | `teams` claim (array of `"<org>/<slug>"`) as `[{slug, organization: {login}}]` |
//! | Discord | `GET /oauth2/authorize` | as GitHub's |
//! | Discord | `POST /api/oauth2/token` | `authorization_code` and `refresh_token` grants |
//! | Discord | `GET /api/v10/users/@me` | the staged claims as a Discord user (`id`, `username`, `global_name`, `email`, `verified`, extras) |
//! | Discord | `GET /api/v10/users/@me/guilds` | `guilds` claim (array of ids) as `[{id, name}]` |
//! | Discord | `GET /api/v10/users/@me/guilds/{id}/member` | `{roles: <guild_roles claim>, user}`; 404 off the `guilds` list |
//!
//! Codes, refresh tokens and their outcomes are staged on the fake exactly as for
//! [`crate::wiremock_issuer::start`]; the access token the mock issues carries the staged claims,
//! so the profile endpoints answer from the bearer alone. Claims a real provider never sends
//! (`roles`, `orgs`, `teams`, `guilds`, `guild_roles`) pass straight through, which is how the conformance
//! suite's role mapping and the gating tests drive these adapters.

use std::sync::Arc;

use mbr_auth_core::Claims;
use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::fake_provider::FakeProvider;
use crate::wiremock_issuer::{
    Authorize, Flavor, MockIssuer, Shared, Token, bearer_claims, mount, unauthorized,
};

/// Start a mock GitHub or Discord serving `fake`.
///
/// # Panics
/// When `flavor` is [`Flavor::Oidc`] (use [`crate::wiremock_issuer::start`]) or the wiremock
/// server cannot bind a loopback port.
pub async fn start_oauth(fake: &FakeProvider, flavor: Flavor) -> MockIssuer {
    assert_ne!(
        flavor,
        Flavor::Oidc,
        "start_oauth: use wiremock_issuer::start for OIDC"
    );
    let server = MockServer::start().await;
    let base = Url::parse(&server.uri()).unwrap_or_else(|e| panic!("wiremock uri: {e}"));
    let shared = Arc::new(Shared::new(fake, base, flavor));
    match flavor {
        Flavor::GitHub => {
            mount(
                &server,
                "GET",
                "/login/oauth/authorize",
                Authorize(Arc::clone(&shared)),
            )
            .await;
            mount(
                &server,
                "POST",
                "/login/oauth/access_token",
                Token(Arc::clone(&shared)),
            )
            .await;
            mount(&server, "GET", "/user", GitHubUser).await;
            mount(&server, "GET", "/user/emails", GitHubEmails).await;
            mount(&server, "GET", "/user/orgs", GitHubOrgs).await;
            mount(&server, "GET", "/user/teams", GitHubTeams).await;
        }
        Flavor::Discord => {
            mount(
                &server,
                "GET",
                "/oauth2/authorize",
                Authorize(Arc::clone(&shared)),
            )
            .await;
            mount(
                &server,
                "POST",
                "/api/oauth2/token",
                Token(Arc::clone(&shared)),
            )
            .await;
            mount(&server, "GET", "/api/v10/users/@me", DiscordMe).await;
            mount(&server, "GET", "/api/v10/users/@me/guilds", DiscordGuilds).await;
            Mock::given(method("GET"))
                .and(path_regex(r"^/api/v10/users/@me/guilds/[^/]+/member$"))
                .respond_with(DiscordMember)
                .mount(&server)
                .await;
        }
        Flavor::Oidc => unreachable!("checked above"),
    }
    MockIssuer { server, shared }
}

/// The standard JWT fields the fake stamps, which no OAuth profile endpoint echoes.
const JWT_FIELDS: [&str; 8] = ["iss", "aud", "exp", "iat", "nbf", "nonce", "azp", "typ"];

fn profile(claims: &Claims) -> serde_json::Map<String, Value> {
    claims
        .iter()
        .filter(|(k, _)| !JWT_FIELDS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn string(claims: &Claims, key: &str) -> Option<String> {
    claims.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn with_bearer(req: &Request, f: impl FnOnce(Claims) -> ResponseTemplate) -> ResponseTemplate {
    bearer_claims(req).map_or_else(unauthorized, f)
}

struct GitHubUser;

impl Respond for GitHubUser {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        with_bearer(req, |claims| {
            let sub = string(&claims, "sub").unwrap_or_default();
            let mut user = profile(&claims);
            user.remove("sub");
            user.insert("id".into(), json!(sub));
            user.insert("login".into(), json!(sub));
            user.insert("name".into(), json!(string(&claims, "name")));
            user.insert("email".into(), json!(string(&claims, "email")));
            user.insert(
                "avatar_url".into(),
                json!(format!("https://avatars.example/{sub}")),
            );
            ResponseTemplate::new(200).set_body_json(Value::Object(user))
        })
    }
}

struct GitHubEmails;

impl Respond for GitHubEmails {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        with_bearer(req, |claims| {
            let emails = claims.get("emails").cloned().unwrap_or_else(|| {
                string(&claims, "email").map_or_else(
                    || json!([]),
                    |email| json!([{ "email": email, "primary": true, "verified": true }]),
                )
            });
            ResponseTemplate::new(200).set_body_json(emails)
        })
    }
}

struct GitHubOrgs;

impl Respond for GitHubOrgs {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        with_bearer(req, |claims| {
            let orgs: Vec<Value> = claims
                .get("orgs")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|o| json!({ "login": o })).collect())
                .unwrap_or_default();
            ResponseTemplate::new(200).set_body_json(orgs)
        })
    }
}

struct GitHubTeams;

impl Respond for GitHubTeams {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        with_bearer(req, |claims| {
            let teams: Vec<Value> = claims
                .get("teams")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .filter_map(|t| t.split_once('/'))
                        .map(
                            |(org, slug)| json!({ "slug": slug, "organization": { "login": org } }),
                        )
                        .collect()
                })
                .unwrap_or_default();
            ResponseTemplate::new(200).set_body_json(teams)
        })
    }
}

struct DiscordMe;

impl Respond for DiscordMe {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        with_bearer(req, |claims| {
            let sub = string(&claims, "sub").unwrap_or_default();
            let mut user = profile(&claims);
            user.remove("sub");
            user.insert("id".into(), json!(sub));
            user.insert("username".into(), json!(sub));
            user.insert("global_name".into(), json!(string(&claims, "name")));
            user.insert("email".into(), json!(string(&claims, "email")));
            user.entry("verified").or_insert(json!(true));
            ResponseTemplate::new(200).set_body_json(Value::Object(user))
        })
    }
}

fn guilds(claims: &Claims) -> Vec<String> {
    claims
        .get("guilds")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|g| g.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

struct DiscordGuilds;

impl Respond for DiscordGuilds {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        with_bearer(req, |claims| {
            let list: Vec<Value> = guilds(&claims)
                .into_iter()
                .map(|id| json!({ "id": id, "name": format!("guild {id}") }))
                .collect();
            ResponseTemplate::new(200).set_body_json(list)
        })
    }
}

struct DiscordMember;

impl Respond for DiscordMember {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        with_bearer(req, |claims| {
            let guild = req
                .url
                .path_segments()
                .and_then(|mut s| s.nth(5).map(str::to_owned))
                .unwrap_or_default();
            if !guilds(&claims).contains(&guild) {
                return ResponseTemplate::new(404)
                    .set_body_json(json!({ "message": "Unknown Guild", "code": 10004 }));
            }
            let roles = claims
                .get("guild_roles")
                .cloned()
                .unwrap_or_else(|| json!([]));
            ResponseTemplate::new(200).set_body_json(json!({
                "roles": roles,
                "user": { "id": string(&claims, "sub") },
            }))
        })
    }
}
