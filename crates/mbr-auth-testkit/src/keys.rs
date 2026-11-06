//! Committed, test-only signing keys under `test_keys/`.
//!
//! Every PEM starts with a `# TEST ONLY` banner line so the fixtures can never be mistaken for
//! real material; [`TestKey::pem`] has that line stripped.

use secrecy::SecretBox;

/// A fixture key: PKCS#8 PEM plus its public JWK.
pub struct TestKey {
    /// PKCS#8 private key PEM, banner removed.
    pub pem: SecretBox<Vec<u8>>,
    /// Public JWK (`kty`, `kid`, `use`, `alg`, and the key parameters).
    pub jwk: serde_json::Value,
    /// The JWS algorithm this key signs with.
    pub alg: jsonwebtoken::Algorithm,
}

impl TestKey {
    fn load(pem: &str, jwk: &str, alg: jsonwebtoken::Algorithm) -> Self {
        let body: String =
            pem.lines()
                .filter(|l| !l.starts_with('#'))
                .fold(String::new(), |mut acc, l| {
                    acc.push_str(l);
                    acc.push('\n');
                    acc
                });
        let jwk = serde_json::from_str(jwk).unwrap_or_else(|e| panic!("fixture JWK: {e}"));
        Self {
            pem: SecretBox::new(Box::new(body.into_bytes())),
            jwk,
            alg,
        }
    }

    /// The fixture's `kid`.
    #[must_use]
    pub fn kid(&self) -> &str {
        self.jwk["kid"].as_str().unwrap_or_default()
    }

    /// The same JWK with a different `kid`.
    #[must_use]
    pub fn jwk_with_kid(&self, kid: &str) -> serde_json::Value {
        let mut jwk = self.jwk.clone();
        jwk["kid"] = serde_json::Value::String(kid.to_owned());
        jwk
    }

    /// The signing key for `jsonwebtoken`.
    ///
    /// # Panics
    /// Never for the committed fixtures; the PEMs are parsed at test time.
    #[must_use]
    pub fn encoding_key(&self) -> jsonwebtoken::EncodingKey {
        use secrecy::ExposeSecret as _;
        let pem = self.pem.expose_secret();
        let key = match self.alg {
            jsonwebtoken::Algorithm::ES256 | jsonwebtoken::Algorithm::ES384 => {
                jsonwebtoken::EncodingKey::from_ec_pem(pem)
            }
            _ => jsonwebtoken::EncodingKey::from_rsa_pem(pem),
        };
        key.unwrap_or_else(|e| panic!("fixture PEM {}: {e}", self.kid()))
    }
}

impl std::fmt::Debug for TestKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestKey")
            .field("kid", &self.kid())
            .field("alg", &self.alg)
            .finish_non_exhaustive()
    }
}

/// RSA-2048, `kid = "test-rsa-1"`, RS256.
#[must_use]
pub fn rsa_test_key() -> TestKey {
    TestKey::load(
        include_str!("../test_keys/rsa_2048.pem"),
        include_str!("../test_keys/rsa_2048.jwk.json"),
        jsonwebtoken::Algorithm::RS256,
    )
}

/// A second RSA-2048 key, `kid = "test-rsa-2"`, for rotation and wrong-key forgeries.
#[must_use]
pub fn rsa_alt_test_key() -> TestKey {
    TestKey::load(
        include_str!("../test_keys/rsa_2048_alt.pem"),
        include_str!("../test_keys/rsa_2048_alt.jwk.json"),
        jsonwebtoken::Algorithm::RS256,
    )
}

/// P-256, `kid = "test-ec-1"`, ES256.
#[must_use]
pub fn ec_test_key() -> TestKey {
    TestKey::load(
        include_str!("../test_keys/ec_p256.pem"),
        include_str!("../test_keys/ec_p256.jwk.json"),
        jsonwebtoken::Algorithm::ES256,
    )
}

/// RSA-2048 standing in for a GitHub App private key, `kid = "test-github-app"`.
#[must_use]
pub fn github_app_test_key() -> TestKey {
    TestKey::load(
        include_str!("../test_keys/github_app.pem"),
        include_str!("../test_keys/github_app.jwk.json"),
        jsonwebtoken::Algorithm::RS256,
    )
}
