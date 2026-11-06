//! [`CredentialSpec`]: exactly one way to authenticate, never printed.

use std::fmt;
use std::path::PathBuf;

use async_nats::ConnectOptions;
use mbr_events_core::{EventsError, Result};
use secrecy::{ExposeSecret as _, SecretString};
use serde::Deserialize;

/// One credential family. `Debug` and `Display` print only the variant name.
///
/// Deserializes from a tagged map, e.g. `{ "kind": "token", "value": "…" }` or
/// `{ "kind": "user_pass", "user": "svc", "password": "…" }`.
#[derive(Clone, Default, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CredentialSpec {
    /// A `.creds` file (JWT + nkey seed), the operator-mode default.
    Creds {
        /// Path of the credentials file; read at connect.
        path: PathBuf,
    },
    /// A bare user nkey seed (`SU…`).
    #[serde(rename = "nkey")]
    NKey {
        /// The seed.
        seed: SecretString,
    },
    /// A shared token.
    Token {
        /// The token.
        value: SecretString,
    },
    /// Username and password.
    UserPass {
        /// The user name.
        user: String,
        /// The password.
        password: SecretString,
    },
    /// Anonymous connection.
    #[default]
    None,
}

impl CredentialSpec {
    /// Build a creds-file credential.
    #[must_use]
    pub fn creds(path: impl Into<PathBuf>) -> Self {
        Self::Creds { path: path.into() }
    }

    /// Build an nkey credential.
    #[must_use]
    pub fn nkey(seed: impl Into<SecretString>) -> Self {
        Self::NKey { seed: seed.into() }
    }

    /// Build a token credential.
    #[must_use]
    pub fn token(value: impl Into<SecretString>) -> Self {
        Self::Token {
            value: value.into(),
        }
    }

    /// Build a user/password credential.
    #[must_use]
    pub fn user_pass(user: impl Into<String>, password: impl Into<SecretString>) -> Self {
        Self::UserPass {
            user: user.into(),
            password: password.into(),
        }
    }

    /// Stable name of the family: `creds`, `nkey`, `token`, `user_pass` or `none`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Creds { .. } => "creds",
            Self::NKey { .. } => "nkey",
            Self::Token { .. } => "token",
            Self::UserPass { .. } => "user_pass",
            Self::None => "none",
        }
    }

    /// Whether any credential is configured.
    #[must_use]
    pub const fn is_some(&self) -> bool {
        !matches!(self, Self::None)
    }

    /// Apply the credential to `opts`.
    ///
    /// # Errors
    /// `Config` when a creds file cannot be read or parsed (the path is named, never the
    /// content) or when an nkey seed is malformed.
    pub async fn apply(&self, opts: ConnectOptions) -> Result<ConnectOptions> {
        match self {
            Self::Creds { path } => opts.credentials_file(path).await.map_err(|e| {
                EventsError::config(format!(
                    "cannot load NATS credentials file {}: {}",
                    path.display(),
                    e.kind()
                ))
            }),
            Self::NKey { seed } => {
                nkeys::KeyPair::from_seed(seed.expose_secret())
                    .map_err(|_| EventsError::config("NATS_NKEY_SEED is not a valid nkey seed"))?;
                Ok(opts.nkey(seed.expose_secret().to_owned()))
            }
            Self::Token { value } => Ok(opts.token(value.expose_secret().to_owned())),
            Self::UserPass { user, password } => {
                Ok(opts.user_and_password(user.clone(), password.expose_secret().to_owned()))
            }
            Self::None => Ok(opts),
        }
    }
}

impl fmt::Debug for CredentialSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.kind())
    }
}

impl fmt::Display for CredentialSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.kind())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_prints_variant_only() {
        let spec = CredentialSpec::token("hunter2");
        assert_eq!(format!("{spec:?}"), "token");
        assert_eq!(spec.to_string(), "token");
        let spec = CredentialSpec::user_pass("svc", "hunter2");
        assert_eq!(format!("{spec:?}"), "user_pass");
        assert!(!format!("{spec:?}").contains("hunter2"));
        assert_eq!(format!("{:?}", CredentialSpec::None), "none");
    }

    #[test]
    fn deserializes_tagged() {
        let spec: CredentialSpec =
            serde_json::from_str(r#"{"kind":"user_pass","user":"svc","password":"pw"}"#).unwrap();
        assert!(matches!(spec, CredentialSpec::UserPass { ref user, .. } if user == "svc"));
        let spec: CredentialSpec = serde_json::from_str(r#"{"kind":"none"}"#).unwrap();
        assert!(!spec.is_some());
        let spec: CredentialSpec =
            serde_json::from_str(r#"{"kind":"creds","path":"/run/x"}"#).unwrap();
        assert_eq!(spec.kind(), "creds");
    }

    #[tokio::test]
    async fn invalid_nkey_seed_is_config() {
        let err = CredentialSpec::nkey("not-a-seed")
            .apply(ConnectOptions::new())
            .await
            .unwrap_err();
        assert!(matches!(err, EventsError::Config(_)), "{err:?}");
    }

    #[tokio::test]
    async fn missing_creds_file_names_path_only() {
        let err = CredentialSpec::creds("/nonexistent/x.creds")
            .apply(ConnectOptions::new())
            .await
            .unwrap_err();
        let text = err.to_string();
        assert!(text.contains("/nonexistent/x.creds"), "{text}");
        assert!(matches!(err, EventsError::Config(_)));
    }
}
