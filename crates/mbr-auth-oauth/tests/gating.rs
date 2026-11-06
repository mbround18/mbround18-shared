//! T039/T040: organisation and guild gating, e-mail resolution, refresh semantics.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{clock, discord, fake, github, pending};
use mbr_auth_core::{AuthError, IdentityProvider, RefreshError, Role};
use mbr_auth_oauth::GUILD_ROLES_CLAIM;
use mbr_auth_testkit::{ClaimsBuilder, Clock};
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::json;

fn claims(sub: &str) -> mbr_auth_core::Claims {
    ClaimsBuilder::new(sub)
        .email(&format!("{sub}@example.test"))
        .name(sub)
        .build()
}

#[tokio::test]
async fn github_allowed_orgs_gate_login() {
    let clock = clock();
    let fake = fake(&clock);
    let mut alice = claims("alice");
    alice.insert("orgs".into(), json!(["Mbround18", "friends"]));
    fake.stage_code("IN", alice.clone());
    fake.stage_code("OUT", {
        let mut c = alice;
        c.insert("orgs".into(), json!(["strangers"]));
        c
    });
    let live = github(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| {
        b.allowed_orgs(["mbround18"])
    })
    .await;
    assert!(
        live.provider
            .config()
            .scopes
            .iter()
            .any(|s| s == "read:org"),
        "allowed_orgs adds read:org"
    );

    let v = live
        .exchange("IN", &pending(&clock, 1))
        .await
        .expect("member");
    assert_eq!(v.identity.subject, "alice");
    assert_eq!(v.identity.issuer, "https://github.com");
    assert_eq!(v.identity.claims["orgs"], json!(["Mbround18", "friends"]));
    assert!(v.identity.roles.contains(&Role::User));
    assert!(v.id_token.is_none());

    let err = live
        .exchange("OUT", &pending(&clock, 2))
        .await
        .expect_err("outsider");
    assert!(matches!(err, AuthError::NotAMember), "{err:?}");
}

#[tokio::test]
async fn github_without_allowed_orgs_skips_the_orgs_call() {
    let clock = clock();
    let fake = fake(&clock);
    fake.stage_code("OK", claims("bob"));
    let live = github(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| b).await;
    let v = live.exchange("OK", &pending(&clock, 3)).await.expect("ok");
    assert!(v.identity.claims.get("orgs").is_none());
    assert_eq!(v.identity.email.as_deref(), Some("bob@example.test"));
    assert_eq!(v.identity.display_name.as_deref(), Some("bob"));
}

#[tokio::test]
async fn github_email_comes_from_the_emails_endpoint() {
    let clock = clock();
    let fake = fake(&clock);
    let mut carol = ClaimsBuilder::new("carol").build();
    carol.insert(
        "emails".into(),
        json!([
            { "email": "old@example.test", "primary": false, "verified": true },
            { "email": "unverified@example.test", "primary": true, "verified": false },
            { "email": "carol@example.test", "primary": true, "verified": true },
        ]),
    );
    fake.stage_code("OK", carol);
    let live = github(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| b).await;
    let v = live.exchange("OK", &pending(&clock, 4)).await.expect("ok");
    assert_eq!(v.identity.email.as_deref(), Some("carol@example.test"));
    assert_eq!(
        v.identity.display_name.as_deref(),
        Some("carol"),
        "falls back to login"
    );
}

#[tokio::test]
async fn github_never_refreshes() {
    let clock = clock();
    let fake = fake(&clock);
    let live = github(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| b).await;
    let err = live
        .refresh(&SecretString::from("anything"))
        .await
        .expect_err("github refresh is rejected");
    assert!(matches!(err, RefreshError::Rejected), "{err:?}");
    assert!(
        live.mock.last_token_request().is_none(),
        "no request was sent"
    );
}

#[tokio::test]
async fn discord_required_guild_gates_login_and_maps_roles() {
    let clock = clock();
    let fake = fake(&clock);
    let mut dave = claims("dave");
    dave.insert("guilds".into(), json!(["111", "222"]));
    dave.insert("guild_roles".into(), json!(["role-admin", "role-member"]));
    fake.stage_code("IN", dave.clone());
    fake.stage_code("OUT", {
        let mut c = dave;
        c.insert("guilds".into(), json!(["999"]));
        c
    });
    let live = discord(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| {
        let mut claims = mbr_auth_core::ClaimsConfig::generic();
        claims.roles.claim = GUILD_ROLES_CLAIM.to_owned();
        claims.roles.admin = vec!["role-admin".to_owned()];
        b.required_guild("222").guild_roles(true).claims(claims)
    })
    .await;
    let scopes = &live.provider.config().scopes;
    assert!(scopes.iter().any(|s| s == "guilds"), "{scopes:?}");
    assert!(
        scopes.iter().any(|s| s == "guilds.members.read"),
        "{scopes:?}"
    );

    let v = live
        .exchange("IN", &pending(&clock, 5))
        .await
        .expect("member");
    assert_eq!(v.identity.issuer, "https://discord.com");
    assert_eq!(v.identity.claims["guilds"], json!(["111", "222"]));
    assert_eq!(
        v.identity.claims[GUILD_ROLES_CLAIM],
        json!(["role-admin", "role-member"])
    );
    assert!(
        v.identity.roles.contains(&Role::Admin),
        "{:?}",
        v.identity.roles
    );
    assert!(v.refresh_token.is_some(), "discord issues refresh tokens");

    let err = live
        .exchange("OUT", &pending(&clock, 6))
        .await
        .expect_err("outsider");
    assert!(matches!(err, AuthError::NotAMember), "{err:?}");
}

#[tokio::test]
async fn discord_drops_unverified_email_and_prefers_global_name() {
    let clock = clock();
    let fake = fake(&clock);
    let mut erin = claims("erin");
    erin.insert("verified".into(), json!(false));
    fake.stage_code("OK", erin);
    let live = discord(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| b).await;
    let v = live.exchange("OK", &pending(&clock, 7)).await.expect("ok");
    assert!(v.identity.email.is_none(), "{:?}", v.identity.email);
    assert_eq!(v.identity.display_name.as_deref(), Some("erin"));
}

#[tokio::test]
async fn discord_refresh_rereads_the_profile() {
    let clock = clock();
    let fake = fake(&clock);
    let token = fake.mint_refresh_token(claims("frank"));
    let live = discord(&fake, Arc::clone(&clock) as Arc<dyn Clock>, |b| b).await;
    let v = live
        .refresh(&SecretString::from(token.as_str()))
        .await
        .expect("refresh");
    assert_eq!(v.identity.subject, "frank");
    assert_ne!(v.access_token.expose_secret(), "");
}

#[tokio::test]
async fn discord_guild_roles_need_a_guild() {
    let err = mbr_auth_oauth::DiscordConfig::builder(
        "id",
        SecretString::from("s"),
        url::Url::parse("https://app.test/auth/callback").unwrap(),
    )
    .guild_roles(true)
    .finish()
    .expect_err("invalid");
    assert!(err.to_string().contains("required_guild"), "{err}");
}
