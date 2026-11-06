//! The app JWT: RS256, `iss = app_id`, backdated a minute, valid nine more.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mbr_auth_jwt::sign::Rs256Key;
use mbr_testkit::Clock;
use secrecy::SecretString;
use serde::Serialize;

use crate::{GitHubAppConfig, GitHubAppError};

/// How far `iat` is set into the past, so a slightly fast GitHub clock still accepts the token.
pub const JWT_SKEW: Duration = Duration::from_secs(60);
/// `exp - now`. GitHub caps app JWTs at ten minutes; nine leaves room for its own skew.
pub const JWT_LIFETIME: Duration = Duration::from_secs(540);

/// The parsed private key, ready to mint app JWTs.
#[derive(Debug)]
pub struct AppJwt {
    key: Rs256Key,
    app_id: u64,
}

#[derive(Serialize)]
struct Claims<'a> {
    iat: u64,
    exp: u64,
    iss: &'a str,
}

impl AppJwt {
    /// Parse the key in `cfg` once.
    ///
    /// # Errors
    /// [`GitHubAppError::Key`] when the PEM is not an RSA private key.
    pub fn from_config(cfg: &GitHubAppConfig) -> Result<Self, GitHubAppError> {
        Ok(Self {
            key: Rs256Key::from_pem(&cfg.private_key)?,
            app_id: cfg.app_id,
        })
    }

    /// Parse the key in `cfg` and mint one token. Prefer [`Self::from_config`] when minting
    /// repeatedly.
    ///
    /// # Errors
    /// As [`Self::from_config`] and [`Self::mint`].
    pub fn mint_once(
        cfg: &GitHubAppConfig,
        clock: &dyn Clock,
    ) -> Result<SecretString, GitHubAppError> {
        Self::from_config(cfg)?.mint(clock)
    }

    /// A fresh JWT: `iat = now - 60s`, `exp = now + 540s`, `iss = app_id`.
    ///
    /// # Errors
    /// [`GitHubAppError::Key`] when signing fails.
    pub fn mint(&self, clock: &dyn Clock) -> Result<SecretString, GitHubAppError> {
        let now = clock.now();
        let claims = Claims {
            iat: unix(now.checked_sub(JWT_SKEW).unwrap_or(UNIX_EPOCH)),
            exp: unix(now + JWT_LIFETIME),
            iss: &self.app_id.to_string(),
        };
        Ok(self.key.sign(&claims, None)?)
    }

    /// The app id the tokens are issued for.
    #[must_use]
    pub const fn app_id(&self) -> u64 {
        self.app_id
    }
}

fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
