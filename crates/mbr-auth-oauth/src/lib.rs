//! OAuth 2.0 social-login adapters implementing `mbr_auth_core::IdentityProvider`: GitHub
//! (`github` feature) and Discord (`discord` feature).
//!
//! Both speak the authorization-code grant with PKCE directly over the workspace `reqwest`
//! through [`OAuthClient`], then build the identity from the provider's profile endpoint. The
//! profile object is the claim set [`mbr_auth_core::claims::map_identity`] sees, with `sub` set
//! to the account id and `name`/`email` normalised, so the usual `ClaimsConfig` role mapping and
//! `required` gating apply unchanged.
//!
//! See `specs/006-auth/data-model.md` §4 and `contracts/identity-provider.md`.

#![forbid(unsafe_code)]

#[cfg(feature = "discord")]
mod discord;
mod env;
mod error;
#[cfg(feature = "github")]
mod github;
mod http;

#[cfg(feature = "discord")]
pub use discord::{
    DEFAULT_DISCORD_SCOPES, DISCORD_GROUPS_CLAIM, DISCORD_GUILD_ROLES_CLAIM, DISCORD_ISSUER,
    Discord, DiscordConfig, DiscordConfigBuilder, GUILD_ROLES_CLAIM,
};
pub use env::DEFAULT_CALLBACK_PATH;
pub use error::OAuthError;
#[cfg(feature = "github")]
pub use github::{
    DEFAULT_GITHUB_SCOPES, GITHUB_GROUPS_CLAIM, GITHUB_ISSUER, GitHub, GitHubConfig,
    GitHubConfigBuilder,
};
pub use http::{HttpError, MAX_BODY_BYTES, OAuthClient, TIMEOUT};
