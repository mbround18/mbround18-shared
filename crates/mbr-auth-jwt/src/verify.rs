//! Token verification on top of the JWKS cache: allow-listed algorithms, injected clock,
//! explicit claim checks.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, errors::ErrorKind};
use mbr_auth_core::Claims;
use mbr_auth_core::ct_eq;
use mbr_testkit::Clock;
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;

use crate::{JwksCache, JwksFetch, JwtError};

/// The only signature algorithms accepted anywhere in this crate.
pub const ALLOWED_ALGS: [Algorithm; 8] = [
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
];

/// The largest clock skew a verifier may be configured to tolerate.
pub const MAX_LEEWAY: Duration = Duration::from_secs(300);

/// Whether `alg` is in [`ALLOWED_ALGS`].
#[must_use]
pub fn is_allowed(alg: Algorithm) -> bool {
    ALLOWED_ALGS.contains(&alg)
}

/// What an ID token must say.
#[derive(Debug, Clone)]
pub struct IdTokenConfig {
    /// Expected `iss`, compared without a trailing slash.
    pub issuer: String,
    /// Expected audience (`aud` must contain it; `azp` must equal it when `aud` has several).
    pub client_id: String,
    /// Tolerated clock skew (default 60 s, at most [`MAX_LEEWAY`]).
    pub leeway: Duration,
}

impl IdTokenConfig {
    /// Defaults: 60 s leeway.
    #[must_use]
    pub fn new(issuer: impl Into<String>, client_id: impl Into<String>) -> Self {
        Self {
            issuer: issuer.into(),
            client_id: client_id.into(),
            leeway: Duration::from_secs(60),
        }
    }

    /// Override the leeway.
    #[must_use]
    pub const fn leeway(mut self, leeway: Duration) -> Self {
        self.leeway = leeway;
        self
    }
}

/// Verifies OIDC ID tokens per `contracts/verifiers.md`.
pub struct IdTokenVerifier<F> {
    cache: Arc<JwksCache<F>>,
    cfg: IdTokenConfig,
    clock: Arc<dyn Clock>,
}

impl<F> std::fmt::Debug for IdTokenVerifier<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdTokenVerifier")
            .field("issuer", &self.cfg.issuer)
            .field("client_id", &self.cfg.client_id)
            .finish_non_exhaustive()
    }
}

impl<F: JwksFetch> IdTokenVerifier<F> {
    /// Build a verifier over a shared cache.
    ///
    /// # Errors
    /// [`JwtError::Config`] when `leeway` exceeds [`MAX_LEEWAY`].
    pub fn new(
        cfg: IdTokenConfig,
        cache: Arc<JwksCache<F>>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, JwtError> {
        if cfg.leeway > MAX_LEEWAY {
            return Err(JwtError::Config(format!(
                "leeway {}s exceeds the {}s maximum",
                cfg.leeway.as_secs(),
                MAX_LEEWAY.as_secs()
            )));
        }
        Ok(Self { cache, cfg, clock })
    }

    /// The key cache.
    #[must_use]
    pub const fn cache(&self) -> &Arc<JwksCache<F>> {
        &self.cache
    }

    /// Verify `id_token` and return its claims.
    ///
    /// # Errors
    /// [`JwtError::Invalid`] with the reason named in the contract; [`JwtError::JwksUnavailable`]
    /// when no key set could ever be fetched.
    pub async fn verify(
        &self,
        id_token: &SecretString,
        expected_nonce: &str,
    ) -> Result<Claims, JwtError> {
        let claims = self.verify_claims(id_token).await?;
        match claims.get("nonce").and_then(Value::as_str) {
            Some(nonce) if ct_eq(nonce, expected_nonce) => Ok(claims),
            _ => Err(JwtError::Invalid("nonce")),
        }
    }

    /// Verify an ID token minted by a refresh grant, which carries no nonce (OIDC Core §12.2).
    ///
    /// Everything else (`signature`, `iss`, `aud`, `exp`, `iat`) is checked exactly as in
    /// [`Self::verify`]. Never use this on the login callback.
    ///
    /// # Errors
    /// As [`Self::verify`], minus `nonce`.
    pub async fn verify_refreshed(&self, id_token: &SecretString) -> Result<Claims, JwtError> {
        self.verify_claims(id_token).await
    }

    async fn verify_claims(&self, id_token: &SecretString) -> Result<Claims, JwtError> {
        let claims = decode_signed(&self.cache, id_token).await?;
        let now = self.clock.now();
        require(&claims, &["exp", "iss", "aud", "sub", "iat"])?;
        check_issuer(&claims, &self.cfg.issuer)?;
        check_audience(&claims, &self.cfg.client_id)?;
        check_times(&claims, now, self.cfg.leeway)?;
        Ok(claims)
    }
}

/// Header → allow-list → key → signature. Returns the raw claims; nothing about them is checked.
pub(crate) async fn decode_signed<F: JwksFetch>(
    cache: &JwksCache<F>,
    token: &SecretString,
) -> Result<Claims, JwtError> {
    let (alg, kid) = parse_header(token.expose_secret())?;
    let jwk = cache.key_for(kid.as_deref(), alg).await?;
    let key = DecodingKey::from_jwk(&jwk).map_err(|_| JwtError::Invalid("alg_not_allowed"))?;
    let mut validation = Validation::new(alg);
    // Time and audience are checked below against the injected clock.
    validation.validate_exp = false;
    validation.validate_nbf = false;
    validation.validate_aud = false;
    validation.required_spec_claims = HashSet::new();
    let data =
        decode::<Claims>(token.expose_secret(), &key, &validation).map_err(|e| match e.kind() {
            ErrorKind::InvalidSignature => JwtError::Invalid("signature"),
            ErrorKind::InvalidAlgorithm => JwtError::Invalid("alg_not_allowed"),
            _ => JwtError::Invalid("malformed"),
        })?;
    Ok(data.claims)
}

/// Read `alg` and `kid` from the JOSE header without going through `jsonwebtoken`, whose header
/// parser rejects `"alg":"none"` as malformed before the allow-list can name the real problem.
fn parse_header(token: &str) -> Result<(Algorithm, Option<String>), JwtError> {
    #[derive(serde::Deserialize)]
    struct Header {
        alg: String,
        #[serde(default)]
        kid: Option<String>,
    }
    let mut segments = token.split('.');
    let segment = segments
        .next()
        .filter(|s| !s.is_empty())
        .ok_or(JwtError::Invalid("malformed"))?;
    if segments.count() != 2 {
        return Err(JwtError::Invalid("malformed"));
    }
    let raw = URL_SAFE_NO_PAD
        .decode(segment)
        .map_err(|_| JwtError::Invalid("malformed"))?;
    let header: Header =
        serde_json::from_slice(&raw).map_err(|_| JwtError::Invalid("malformed"))?;
    let alg = header
        .alg
        .parse::<Algorithm>()
        .map_err(|_| JwtError::Invalid("alg_not_allowed"))?;
    if !is_allowed(alg) {
        return Err(JwtError::Invalid("alg_not_allowed"));
    }
    Ok((alg, header.kid))
}

pub(crate) fn require(claims: &Claims, names: &[&str]) -> Result<(), JwtError> {
    if names.iter().all(|n| claims.contains_key(*n)) {
        Ok(())
    } else {
        Err(JwtError::Invalid("missing_claim"))
    }
}

pub(crate) fn check_issuer(claims: &Claims, expected: &str) -> Result<(), JwtError> {
    let iss = claims
        .get("iss")
        .and_then(Value::as_str)
        .ok_or(JwtError::Invalid("issuer"))?;
    if iss.trim_end_matches('/') == expected.trim_end_matches('/') {
        Ok(())
    } else {
        Err(JwtError::Invalid("issuer"))
    }
}

/// `aud` as a list, accepting the string and array encodings.
pub(crate) fn audiences(claims: &Claims) -> Vec<&str> {
    match claims.get("aud") {
        Some(Value::String(s)) => vec![s.as_str()],
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn check_audience(claims: &Claims, client_id: &str) -> Result<(), JwtError> {
    let auds = audiences(claims);
    if !auds.contains(&client_id) {
        return Err(JwtError::Invalid("audience"));
    }
    if auds.len() > 1 {
        match claims.get("azp").and_then(Value::as_str) {
            Some(azp) if azp == client_id => {}
            _ => return Err(JwtError::Invalid("azp")),
        }
    }
    Ok(())
}

pub(crate) fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn numeric(claims: &Claims, name: &str) -> Result<Option<u64>, JwtError> {
    match claims.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .or_else(|| v.as_f64().map(float_secs))
            .map(Some)
            .ok_or(JwtError::Invalid("malformed")),
    }
}

/// Fractional `NumericDate` values are truncated; negatives clamp to zero.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "`as` saturates: negatives become 0 and out-of-range values become u64::MAX"
)]
const fn float_secs(f: f64) -> u64 {
    f as u64
}

/// `exp > now - leeway`; `nbf <= now + leeway` and `iat <= now + leeway` when present.
pub(crate) fn check_times(
    claims: &Claims,
    now: SystemTime,
    leeway: Duration,
) -> Result<(), JwtError> {
    let now = unix(now);
    let leeway = leeway.as_secs();
    let exp = numeric(claims, "exp")?.ok_or(JwtError::Invalid("missing_claim"))?;
    if exp <= now.saturating_sub(leeway) {
        return Err(JwtError::Invalid("expired"));
    }
    if let Some(nbf) = numeric(claims, "nbf")?
        && nbf > now + leeway
    {
        return Err(JwtError::Invalid("not_yet_valid"));
    }
    if let Some(iat) = numeric(claims, "iat")?
        && iat > now + leeway
    {
        return Err(JwtError::Invalid("not_yet_valid"));
    }
    Ok(())
}
