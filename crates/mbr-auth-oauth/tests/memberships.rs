//! T043/T044: GitHub org/team and Discord guild membership mapping (R12, FR-025).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use common::{clock, discord, fake, github, pending};
use mbr_auth_core::{GroupPath, IdentityProvider as _, ScopedRole};
use mbr_auth_oauth::{DiscordConfig, GitHubConfig, OAuthError};
use mbr_auth_testkit::{ClaimsBuilder, Clock};
use secrecy::SecretString;
use serde_json::json;
use url::Url;

fn claims(sub: &str) -> mbr_auth_core::Claims {
    ClaimsBuilder::new(sub)
        .email(&format!("{sub}@example.test"))
        .name(sub)
        .build()
}

fn groups(v: &mbr_auth_core::VerifiedIdentity) -> Vec<&str> {
    v.identity
        .memberships
        .groups
        .iter()
        .map(GroupPath::as_str)
        .collect()
}

async fn paths(mock: &mbr_auth_testkit::wiremock_issuer::MockIssuer) -> Vec<String> {
    mock.server()
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|r| {
            r.url.query().map_or_else(
                || r.url.path().to_owned(),
                |q| format!("{}?{q}", r.url.path()),
            )
        })
        .collect()
}

#[tokio::test]
async fn github_maps_orgs_and_teams_onto_groups() {
    let clock = clock();
    let fake = fake(&clock);
    let mut alice = claims("alice");
    alice.insert("orgs".into(), json!(["acme", "other"]));
    alice.insert("teams".into(), json!(["acme/ops", "acme/sre", "other/x"]));
    fake.stage_code("OK", alice);
    let live = github(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| {
        b.map_memberships(true).membership_orgs(["ACME"])
    })
    .await;
    assert!(
        live.provider
            .config()
            .scopes
            .iter()
            .any(|s| s == "read:org"),
        "map_memberships adds read:org"
    );
    let v = live.exchange("OK", &pending(&clock, 1)).await.expect("ok");
    assert_eq!(groups(&v), ["/acme", "/acme/ops", "/acme/sre"]);
    assert!(
        paths(&live.mock)
            .await
            .contains(&"/user/teams?per_page=100".to_owned())
    );
}

#[tokio::test]
async fn github_mapping_without_filter_keeps_every_org() {
    let clock = clock();
    let fake = fake(&clock);
    let mut bob = claims("bob");
    bob.insert("orgs".into(), json!(["acme", "other"]));
    bob.insert("teams".into(), json!(["other/x"]));
    fake.stage_code("OK", bob);
    let live = github(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| {
        b.map_memberships(true)
    })
    .await;
    let v = live.exchange("OK", &pending(&clock, 2)).await.expect("ok");
    assert_eq!(groups(&v), ["/acme", "/other", "/other/x"]);
}

#[tokio::test]
async fn github_mapping_reuses_the_gated_org_list() {
    let clock = clock();
    let fake = fake(&clock);
    let mut carol = claims("carol");
    carol.insert("orgs".into(), json!(["acme"]));
    fake.stage_code("OK", carol);
    let live = github(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| {
        b.allowed_orgs(["acme"]).map_memberships(true)
    })
    .await;
    let v = live.exchange("OK", &pending(&clock, 3)).await.expect("ok");
    assert_eq!(groups(&v), ["/acme"]);
    let orgs_calls = paths(&live.mock)
        .await
        .iter()
        .filter(|p| p.as_str() == "/user/orgs")
        .count();
    assert_eq!(orgs_calls, 1, "/user/orgs is fetched once");
}

#[tokio::test]
async fn github_mapping_off_adds_no_scope_and_no_calls() {
    let clock = clock();
    let fake = fake(&clock);
    let mut dave = claims("dave");
    dave.insert("orgs".into(), json!(["acme"]));
    dave.insert("teams".into(), json!(["acme/ops"]));
    fake.stage_code("OK", dave);
    let live = github(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| b).await;
    assert!(
        !live
            .provider
            .config()
            .scopes
            .iter()
            .any(|s| s == "read:org"),
        "FR-025: no extra scope"
    );
    let v = live.exchange("OK", &pending(&clock, 4)).await.expect("ok");
    assert_eq!(groups(&v), Vec::<&str>::new());
    let calls = paths(&live.mock).await;
    assert!(
        !calls
            .iter()
            .any(|p| p.starts_with("/user/orgs") || p.starts_with("/user/teams")),
        "FR-025: no extra calls, got {calls:?}"
    );
}

fn origin() -> Url {
    Url::parse("https://app.example.com").unwrap()
}

#[test]
fn github_membership_env_and_validation() {
    let env: HashMap<String, String> = [
        ("GITHUB_CLIENT_ID", "id"),
        ("GITHUB_CLIENT_SECRET", "shh"),
        ("GITHUB_MAP_ORGS", "true"),
        ("GITHUB_MEMBERSHIP_ORGS", "acme, friends"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let cfg = GitHubConfig::from_env(&env, &origin()).expect("config");
    assert!(cfg.map_memberships);
    assert_eq!(cfg.membership_orgs, ["acme", "friends"]);
    assert!(cfg.scopes.iter().any(|s| s == "read:org"));

    let err = GitHubConfig::builder("id", SecretString::from("s"), origin())
        .membership_orgs(["acme"])
        .finish()
        .expect_err("filter without mapping");
    assert!(matches!(err, OAuthError::Config(_)), "{err:?}");
}

#[tokio::test]
async fn discord_maps_guild_membership_onto_groups_and_scoped_roles() {
    let clock = clock();
    let fake = fake(&clock);
    let mut erin = claims("erin");
    erin.insert("guilds".into(), json!(["111", "222"]));
    erin.insert("guild_roles".into(), json!(["r1", "r2"]));
    fake.stage_code("OK", erin);
    let live = discord(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| {
        b.map_guilds(["111", "333"])
    })
    .await;
    let scopes = &live.provider.config().scopes;
    assert!(scopes.iter().any(|s| s == "guilds"));
    assert!(scopes.iter().any(|s| s == "guilds.members.read"));

    let v = live.exchange("OK", &pending(&clock, 5)).await.expect("ok");
    assert_eq!(groups(&v), ["/111"], "333 answered 404: not a member");
    let roles = &v.identity.memberships.roles;
    assert!(roles.contains(&ScopedRole::resource("111", "r1")));
    assert!(roles.contains(&ScopedRole::resource("111", "r2")));
    assert_eq!(roles.len(), 2);
    let calls = paths(&live.mock).await;
    assert!(
        !calls.iter().any(|p| p == "/api/v10/users/@me/guilds"),
        "no guild list call without required_guild, got {calls:?}"
    );
}

#[tokio::test]
async fn discord_mapping_off_adds_no_scope_and_no_calls() {
    let clock = clock();
    let fake = fake(&clock);
    let mut finn = claims("finn");
    finn.insert("guilds".into(), json!(["111"]));
    fake.stage_code("OK", finn);
    let live = discord(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| b).await;
    assert!(
        !live
            .provider
            .config()
            .scopes
            .iter()
            .any(|s| s.starts_with("guilds")),
        "FR-025: no extra scope"
    );
    let v = live.exchange("OK", &pending(&clock, 6)).await.expect("ok");
    assert_eq!(groups(&v), Vec::<&str>::new());
    assert!(v.identity.memberships.roles.is_empty());
    let calls = paths(&live.mock).await;
    assert!(
        !calls.iter().any(|p| p.contains("/guilds")),
        "FR-025: no extra calls, got {calls:?}"
    );
}

#[test]
fn discord_map_guilds_env_and_validation() {
    let env: HashMap<String, String> = [
        ("DISCORD_CLIENT_ID", "id"),
        ("DISCORD_CLIENT_SECRET", "shh"),
        ("DISCORD_MAP_GUILDS", "111,222"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let cfg = DiscordConfig::from_env(&env, &origin()).expect("config");
    assert_eq!(cfg.map_guilds, ["111", "222"]);
    assert!(cfg.scopes.iter().any(|s| s == "guilds.members.read"));

    let mut claims = mbr_auth_core::ClaimsConfig::generic();
    claims.memberships.client_roles = Some("resource_access".into());
    let err = DiscordConfig::builder("id", SecretString::from("s"), origin())
        .claims(claims)
        .map_guilds(["111"])
        .finish()
        .expect_err("client_roles already taken");
    assert!(matches!(err, OAuthError::Config(_)), "{err:?}");
}
