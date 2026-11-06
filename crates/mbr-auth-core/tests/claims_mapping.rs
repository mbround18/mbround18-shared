//! `ClaimsConfig` presets against Keycloak-shaped and generic token payloads.

use mbr_auth_core::claims::{Claims, ClaimsConfig, lookup, map_identity};
use mbr_auth_core::{AuthError, Role};

fn claims(json: serde_json::Value) -> Claims {
    match json {
        serde_json::Value::Object(m) => m,
        _ => unreachable!("fixture is an object"),
    }
}

#[test]
fn keycloak_realm_roles() {
    let c = claims(serde_json::json!({
        "sub": "u1", "email": "a@b.c", "preferred_username": "ann",
        "realm_access": { "roles": ["admin", "offline_access"] }
    }));
    let id = map_identity(&c, "https://kc/realms/r", &ClaimsConfig::keycloak()).unwrap();
    assert_eq!(id.subject, "u1");
    assert_eq!(id.email.as_deref(), Some("a@b.c"));
    assert_eq!(
        id.display_name.as_deref(),
        Some("ann"),
        "falls back to preferred_username"
    );
    assert!(id.has_role(Role::Admin));
    assert!(
        id.has_role(Role::User),
        "empty `user` list means every member is a user"
    );
    assert!(!id.has_role(Role::Owner));
    assert_eq!(id.user_id().as_str(), "https://kc/realms/r#u1");
}

#[test]
fn keycloak_client_roles_with_dotted_client_id() {
    let c = claims(serde_json::json!({
        "sub": "u2",
        "resource_access": { "keel.app": { "roles": ["owner"] }, "other": { "roles": ["admin"] } }
    }));
    let cfg = ClaimsConfig::keycloak_client("keel.app");
    assert_eq!(cfg.roles.claim, "resource_access[\"keel.app\"].roles");
    let id = map_identity(&c, "i", &cfg).unwrap();
    assert!(id.has_role(Role::Owner));
    assert!(
        !id.has_role(Role::Admin),
        "other client's roles are ignored"
    );
}

#[test]
fn string_roles_claim_is_split() {
    let c = claims(serde_json::json!({ "sub": "u3", "roles": "admin user" }));
    let id = map_identity(&c, "i", &ClaimsConfig::generic()).unwrap();
    assert!(id.has_role(Role::Admin));
}

#[test]
fn required_gate() {
    let mut cfg = ClaimsConfig::generic();
    cfg.roles.required = vec!["member".into(), "staff".into()];
    let no = claims(serde_json::json!({ "sub": "u4", "roles": ["guest"] }));
    assert!(matches!(
        map_identity(&no, "i", &cfg),
        Err(AuthError::NotAMember)
    ));
    let yes = claims(serde_json::json!({ "sub": "u4", "roles": ["staff"] }));
    assert!(map_identity(&yes, "i", &cfg).is_ok());
}

#[test]
fn explicit_user_list_restricts_user_role() {
    let mut cfg = ClaimsConfig::generic();
    cfg.roles.user = vec!["member".into()];
    let c = claims(serde_json::json!({ "sub": "u5", "roles": ["admin"] }));
    let id = map_identity(&c, "i", &cfg).unwrap();
    assert!(id.has_role(Role::Admin));
    assert!(!id.has_role(Role::User));
}

#[test]
fn missing_subject_is_invalid_token() {
    let c = claims(serde_json::json!({ "email": "x@y" }));
    assert!(matches!(
        map_identity(&c, "i", &ClaimsConfig::generic()),
        Err(AuthError::InvalidToken(_))
    ));
}

#[test]
fn lookup_paths() {
    let c = claims(serde_json::json!({ "a": { "b": [ { "c": 1 } ] }, "x.y": 2 }));
    assert_eq!(lookup(&c, "a.b[0].c"), Some(&serde_json::json!(1)));
    assert_eq!(lookup(&c, "a.b.0.c"), Some(&serde_json::json!(1)));
    assert_eq!(lookup(&c, "[\"x.y\"]"), Some(&serde_json::json!(2)));
    assert_eq!(lookup(&c, "a.zz"), None);
    assert_eq!(lookup(&c, "a.b.c"), None);
}
