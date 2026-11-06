//! Relying-party configuration, from a builder or from `PASSKEY_*` variables.

use std::time::Duration;

use mbr_config::Lookup;
use url::Url;
use webauthn_rs_core::proto::UserVerificationPolicy;

use crate::PasskeyError;

/// Relying-party id override; defaults to the host of the public origin.
pub const PASSKEY_RP_ID: &str = "PASSKEY_RP_ID";
/// Human-readable relying-party name; defaults to the host of the public origin.
pub const PASSKEY_RP_NAME: &str = "PASSKEY_RP_NAME";
/// Challenge lifetime in seconds (30..=900, default 300).
pub const PASSKEY_CHALLENGE_TTL_SECS: &str = "PASSKEY_CHALLENGE_TTL_SECS";
/// `true` downgrades user verification from `required` to `preferred`. Dangerous: a stolen
/// security key then logs in without a PIN or biometric.
pub const PASSKEY_DANGER_UV_PREFERRED: &str = "PASSKEY_DANGER_UV_PREFERRED";

const DEFAULT_TTL: Duration = Duration::from_secs(300);
const MIN_TTL: Duration = Duration::from_secs(30);
const MAX_TTL: Duration = Duration::from_mins(15);

/// A validated relying party.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasskeyConfig {
    /// The relying-party id: the origin's host or a registrable parent of it.
    pub rp_id: String,
    /// Shown by authenticators during registration.
    pub rp_name: String,
    /// The one origin assertions are accepted from.
    pub rp_origin: Url,
    /// How long a registration or login challenge stays valid.
    pub challenge_ttl: Duration,
    /// User verification `preferred` instead of `required`.
    pub danger_user_verification_preferred: bool,
}

impl PasskeyConfig {
    /// Start from the public origin; every other field has a default.
    #[must_use]
    pub const fn builder(rp_origin: Url) -> PasskeyConfigBuilder {
        PasskeyConfigBuilder {
            rp_origin,
            rp_id: None,
            rp_name: None,
            challenge_ttl: DEFAULT_TTL,
            danger_user_verification_preferred: false,
        }
    }

    /// Read `PASSKEY_*` from `lookup`, with `public_origin` as the relying-party origin.
    ///
    /// # Errors
    /// Unparseable values, or anything [`PasskeyConfigBuilder::finish`] rejects.
    pub fn from_env<L: Lookup>(lookup: &L, public_origin: &Url) -> Result<Self, PasskeyError> {
        let get = |key: &str| {
            lookup
                .get(key)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let mut b = Self::builder(public_origin.clone());
        if let Some(id) = get(PASSKEY_RP_ID) {
            b = b.rp_id(id);
        }
        if let Some(name) = get(PASSKEY_RP_NAME) {
            b = b.rp_name(name);
        }
        if let Some(raw) = get(PASSKEY_CHALLENGE_TTL_SECS) {
            let secs: u64 = raw.parse().map_err(|_| {
                PasskeyError::Config(format!("{PASSKEY_CHALLENGE_TTL_SECS}: expected seconds"))
            })?;
            b = b.challenge_ttl(Duration::from_secs(secs));
        }
        if let Some(raw) = get(PASSKEY_DANGER_UV_PREFERRED) {
            let flag = match raw.to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => true,
                "0" | "false" | "no" | "off" => false,
                _ => {
                    return Err(PasskeyError::Config(format!(
                        "{PASSKEY_DANGER_UV_PREFERRED}: expected true or false"
                    )));
                }
            };
            b = b.danger_user_verification_preferred(flag);
        }
        b.finish()
    }

    /// The policy sent to authenticators.
    #[must_use]
    pub const fn user_verification_policy(&self) -> UserVerificationPolicy {
        if self.danger_user_verification_preferred {
            UserVerificationPolicy::Preferred
        } else {
            UserVerificationPolicy::Required
        }
    }

    fn validate(&self) -> Result<(), PasskeyError> {
        let origin = &self.rp_origin;
        let host = match origin.host() {
            Some(url::Host::Domain(d)) => d.to_ascii_lowercase(),
            Some(_) => {
                return Err(PasskeyError::Config(
                    "rp_origin must use a DNS name, not an IP address".into(),
                ));
            }
            None => return Err(PasskeyError::Config("rp_origin has no host".into())),
        };
        match origin.scheme() {
            "https" => {}
            "http" if host == "localhost" => {}
            scheme => {
                return Err(PasskeyError::Config(format!(
                    "rp_origin must use https (got {scheme}://{host}); http is allowed for localhost only"
                )));
            }
        }
        if origin.path() != "/" || origin.query().is_some() || origin.fragment().is_some() {
            return Err(PasskeyError::Config(
                "rp_origin must be a bare origin: no path, query or fragment".into(),
            ));
        }
        let rp_id = self.rp_id.to_ascii_lowercase();
        if rp_id.is_empty() {
            return Err(PasskeyError::Config("rp_id must not be empty".into()));
        }
        if !(host == rp_id || host.ends_with(&format!(".{rp_id}"))) {
            return Err(PasskeyError::Config(format!(
                "rp_id {rp_id:?} must equal the origin host {host:?} or be a parent domain of it"
            )));
        }
        if rp_id != "localhost" && rp_id.split('.').filter(|l| !l.is_empty()).count() < 2 {
            return Err(PasskeyError::Config(format!(
                "rp_id {rp_id:?} is a public suffix; use at least a registrable domain"
            )));
        }
        if self.rp_name.trim().is_empty() {
            return Err(PasskeyError::Config("rp_name must not be empty".into()));
        }
        if self.challenge_ttl < MIN_TTL || self.challenge_ttl > MAX_TTL {
            return Err(PasskeyError::Config(format!(
                "challenge_ttl must be between {}s and {}s",
                MIN_TTL.as_secs(),
                MAX_TTL.as_secs()
            )));
        }
        Ok(())
    }
}

/// Builds a [`PasskeyConfig`].
#[derive(Clone, Debug)]
pub struct PasskeyConfigBuilder {
    rp_origin: Url,
    rp_id: Option<String>,
    rp_name: Option<String>,
    challenge_ttl: Duration,
    danger_user_verification_preferred: bool,
}

impl PasskeyConfigBuilder {
    /// Relying-party id (default: the origin host).
    #[must_use]
    pub fn rp_id(mut self, rp_id: impl Into<String>) -> Self {
        self.rp_id = Some(rp_id.into());
        self
    }

    /// Relying-party name (default: the origin host).
    #[must_use]
    pub fn rp_name(mut self, rp_name: impl Into<String>) -> Self {
        self.rp_name = Some(rp_name.into());
        self
    }

    /// Challenge lifetime (default 5 minutes; 30 seconds to 15 minutes).
    #[must_use]
    pub const fn challenge_ttl(mut self, ttl: Duration) -> Self {
        self.challenge_ttl = ttl;
        self
    }

    /// Downgrade user verification to `preferred`.
    #[must_use]
    pub const fn danger_user_verification_preferred(mut self, yes: bool) -> Self {
        self.danger_user_verification_preferred = yes;
        self
    }

    /// Validate.
    ///
    /// # Errors
    /// A non-https (or non-localhost) origin, an origin with a path, an `rp_id` that is not
    /// the origin host or a registrable parent of it, an empty `rp_name`, or a TTL out of range.
    pub fn finish(self) -> Result<PasskeyConfig, PasskeyError> {
        let host = self
            .rp_origin
            .host_str()
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let cfg = PasskeyConfig {
            rp_id: self
                .rp_id
                .unwrap_or_else(|| host.clone())
                .to_ascii_lowercase(),
            rp_name: self.rp_name.unwrap_or(host),
            rp_origin: self.rp_origin,
            challenge_ttl: self.challenge_ttl,
            danger_user_verification_preferred: self.danger_user_verification_preferred,
        };
        cfg.validate()?;
        Ok(cfg)
    }
}
