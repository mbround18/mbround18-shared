//! `from_env` for both adapters.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use mbr_auth_oauth::{DiscordConfig, GitHubConfig, OAuthError};
use secrecy::ExposeSecret as _;
use url::Url;

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn origin() -> Url {
    Url::parse("https://app.example.com").unwrap()
}

#[test]
fn github_from_env_defaults() {
    let cfg = GitHubConfig::from_env(
        &env(&[
            ("GITHUB_CLIENT_ID", "Iv1.abc"),
            ("GITHUB_CLIENT_SECRET", "shh"),
        ]),
        &origin(),
    )
    .expect("config");
    assert_eq!(cfg.client_id, "Iv1.abc");
    assert_eq!(cfg.client_secret.expose_secret(), "shh");
    assert_eq!(
        cfg.redirect_url.as_str(),
        "https://app.example.com/auth/callback"
    );
    assert_eq!(cfg.oauth_url.as_str(), "https://github.com/");
    assert_eq!(cfg.api_url.as_str(), "https://api.github.com/");
    assert_eq!(cfg.scopes, ["read:user", "user:email"]);
    assert_eq!(cfg.allowed_orgs, Vec::<String>::new());
}

#[test]
fn github_from_env_full() {
    let cfg = GitHubConfig::from_env_prefixed(
        &env(&[
            ("GH_CLIENT_ID", "id"),
            ("GH_CLIENT_SECRET", "shh"),
            ("GH_REDIRECT_URL", "https://other.example.com/cb"),
            ("GH_OAUTH_URL", "https://ghes.example.com"),
            ("GH_API_URL", "https://ghes.example.com/api/v3"),
            ("GH_SCOPES", "read:user"),
            ("GH_ALLOWED_ORGS", "acme, Globex"),
            ("GH_ROLES_CLAIM", "orgs"),
            ("GH_ROLE_ADMIN", "acme"),
        ]),
        "GH",
        &origin(),
    )
    .expect("config");
    assert_eq!(cfg.redirect_url.as_str(), "https://other.example.com/cb");
    assert_eq!(cfg.api_url.as_str(), "https://ghes.example.com/api/v3");
    assert_eq!(
        cfg.scopes,
        ["read:user", "read:org"],
        "read:org added for allowed_orgs"
    );
    assert_eq!(cfg.allowed_orgs, ["acme", "Globex"]);
    assert_eq!(cfg.claims.roles.claim, "orgs");
    assert_eq!(cfg.claims.roles.admin, ["acme"]);
}

#[test]
fn github_from_env_missing_and_insecure() {
    let err = GitHubConfig::from_env(&env(&[("GITHUB_CLIENT_SECRET", "x")]), &origin())
        .expect_err("missing id");
    assert!(
        matches!(&err, OAuthError::Config(m) if m.contains("GITHUB_CLIENT_ID")),
        "{err}"
    );

    let err = GitHubConfig::from_env(&env(&[("GITHUB_CLIENT_ID", "x")]), &origin())
        .expect_err("missing secret");
    assert!(
        matches!(&err, OAuthError::Config(m) if m.contains("GITHUB_CLIENT_SECRET")),
        "{err}"
    );

    let err = GitHubConfig::from_env(
        &env(&[
            ("GITHUB_CLIENT_ID", "x"),
            ("GITHUB_CLIENT_SECRET", "x"),
            ("GITHUB_API_URL", "http://ghes.example.com"),
        ]),
        &origin(),
    )
    .expect_err("plain http");
    assert!(
        matches!(&err, OAuthError::Config(m) if m.contains("https")),
        "{err}"
    );
}

#[test]
fn discord_from_env() {
    let cfg = DiscordConfig::from_env(
        &env(&[
            ("DISCORD_CLIENT_ID", "123"),
            ("DISCORD_CLIENT_SECRET", "shh"),
            ("DISCORD_REQUIRED_GUILD", "456"),
            ("DISCORD_GUILD_ROLES", "true"),
        ]),
        &origin(),
    )
    .expect("config");
    assert_eq!(
        cfg.redirect_url.as_str(),
        "https://app.example.com/auth/callback"
    );
    assert_eq!(cfg.base_url.as_str(), "https://discord.com/");
    assert_eq!(cfg.required_guild.as_deref(), Some("456"));
    assert!(cfg.guild_roles);
    assert_eq!(
        cfg.scopes,
        ["identify", "email", "guilds", "guilds.members.read"]
    );

    let err = DiscordConfig::from_env(
        &env(&[
            ("DISCORD_CLIENT_ID", "123"),
            ("DISCORD_CLIENT_SECRET", "shh"),
            ("DISCORD_GUILD_ROLES", "maybe"),
        ]),
        &origin(),
    )
    .expect_err("bad bool");
    assert!(
        matches!(&err, OAuthError::Config(m) if m.contains("DISCORD_GUILD_ROLES")),
        "{err}"
    );
}
