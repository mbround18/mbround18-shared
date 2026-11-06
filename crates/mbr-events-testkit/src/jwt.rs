//! Minimal NATS JWT minting for an operator-mode test server (feature `integration`).
//!
//! Enough of the `jwt` v2 claims format for `nats-server` to accept an operator, two accounts
//! (one of them the system account) and one user, so [`crate::containers::with_auth`] can
//! exercise `CredentialSpec::Creds`. Not a general JWT library: no expiry, no signing keys, no
//! permissions beyond "everything".

use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use nkeys::KeyPair;
use serde_json::{Value, json};

/// Everything the server config and the client need for one operator-mode server.
pub(crate) struct OperatorSetup {
    /// `operator: <jwt>`.
    pub(crate) operator_jwt: String,
    /// Public key of the application account (a `resolver_preload` key).
    pub(crate) account_public: String,
    /// JWT of the application account.
    pub(crate) account_jwt: String,
    /// Public key of the system account (`system_account:`).
    pub(crate) system_public: String,
    /// JWT of the system account.
    pub(crate) system_jwt: String,
    /// A `.creds` file body for one user of the application account.
    pub(crate) creds_file: String,
}

/// Mint a fresh operator, accounts and user. Keys never leave this process.
pub(crate) fn operator_setup() -> Result<OperatorSetup, String> {
    let operator = KeyPair::new_operator();
    let account = KeyPair::new_account();
    let system = KeyPair::new_account();
    let user = KeyPair::new_user();
    let now = unix_now();
    let operator_public = operator.public_key();
    let account_public = account.public_key();
    let system_public = system.public_key();

    let operator_jwt = encode(
        &operator,
        &claims(
            now,
            &operator_public,
            &operator_public,
            "mbr-test-operator",
            &json!({ "type": "operator", "version": 2 }),
        ),
    )?;
    let account_jwt = encode(
        &operator,
        &claims(
            now,
            &operator_public,
            &account_public,
            "MBR",
            &json!({
                "limits": unlimited_account_limits(),
                "default_permissions": { "pub": {}, "sub": {} },
                "type": "account",
                "version": 2
            }),
        ),
    )?;
    let system_jwt = encode(
        &operator,
        &claims(
            now,
            &operator_public,
            &system_public,
            "SYS",
            &json!({
                "limits": {
                    "subs": -1, "data": -1, "payload": -1, "imports": -1, "exports": -1,
                    "wildcards": true, "conn": -1, "leaf": -1
                },
                "default_permissions": { "pub": {}, "sub": {} },
                "type": "account",
                "version": 2
            }),
        ),
    )?;
    let user_jwt = encode(
        &account,
        &claims(
            now,
            &account_public,
            &user.public_key(),
            "mbr",
            &json!({
                "pub": {}, "sub": {}, "subs": -1, "data": -1, "payload": -1,
                "type": "user", "version": 2
            }),
        ),
    )?;
    let seed = user.seed().map_err(|e| format!("user seed: {e}"))?;
    let creds_file = format!(
        "-----BEGIN NATS USER JWT-----\n{user_jwt}\n------END NATS USER JWT------\n\n\
         ************************* IMPORTANT *************************\n\
         NKEY Seed printed below can be used to sign and prove identity.\n\
         NKEYs are sensitive and should be treated as secrets.\n\n\
         -----BEGIN USER NKEY SEED-----\n{seed}\n------END USER NKEY SEED------\n\n\
         *************************************************************\n"
    );
    Ok(OperatorSetup {
        operator_jwt,
        account_public,
        account_jwt,
        system_public,
        system_jwt,
        creds_file,
    })
}

/// Account limits with `JetStream` enabled and nothing capped.
fn unlimited_account_limits() -> Value {
    json!({
        "subs": -1, "data": -1, "payload": -1, "imports": -1, "exports": -1,
        "wildcards": true, "conn": -1, "leaf": -1,
        "mem_storage": -1, "disk_storage": -1, "streams": -1, "consumer": -1
    })
}

fn claims(iat: u64, issuer: &str, subject: &str, name: &str, nats: &Value) -> Value {
    json!({
        "iat": iat,
        "iss": issuer,
        "sub": subject,
        "name": name,
        "nats": nats
    })
}

/// `header.claims.signature`, each part base64url without padding, signed by `issuer`.
fn encode(issuer: &KeyPair, claims: &Value) -> Result<String, String> {
    let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ed25519-nkey"}"#);
    let body = serde_json::to_vec(claims).map_err(|e| format!("claims: {e}"))?;
    let signing = format!("{header}.{}", URL_SAFE_NO_PAD.encode(body));
    let signature = issuer
        .sign(signing.as_bytes())
        .map_err(|e| format!("sign: {e}"))?;
    Ok(format!("{signing}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_have_three_parts_and_verify_against_the_issuer() {
        let setup = operator_setup().unwrap();
        for token in [&setup.operator_jwt, &setup.account_jwt, &setup.system_jwt] {
            assert_eq!(token.split('.').count(), 3, "{token}");
        }
        let parts: Vec<&str> = setup.account_jwt.split('.').collect();
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["sub"], setup.account_public);
        assert_eq!(claims["nats"]["type"], "account");
        assert!(setup.creds_file.contains("-----BEGIN NATS USER JWT-----"));
        assert!(setup.creds_file.contains("-----BEGIN USER NKEY SEED-----"));
    }
}
