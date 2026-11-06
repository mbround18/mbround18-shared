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

/// fathom keel's `RoleMapping { claim: "realm_access.roles", owner, admin, user, required }`
/// (keel `config.rs` / `identity.rs::mapped`) reproduced row for row. keel keeps one
/// `InstanceRole`; here that is `Identity::primary_role()`.
type KeelRow = (&'static [&'static str], Option<Role>, Option<Option<Role>>);

#[test]
fn keel_role_mapping_parity() {
    let mut keel = ClaimsConfig::keycloak();
    keel.roles.owner = vec!["keel-owner".into()];
    keel.roles.admin = vec!["keel-admin".into()];
    keel.roles.user = vec!["keel-user".into()];
    let required = {
        let mut c = keel.clone();
        c.roles = c.roles.require_mapped();
        c
    };
    assert_eq!(
        required.roles.required,
        ["keel-owner", "keel-admin", "keel-user"]
    );
    let token = |roles: &[&str]| {
        claims(serde_json::json!({
            "sub": "u", "realm_access": { "roles": roles }
        }))
    };
    // (realm roles, keel InstanceRole with required=false, with required=true)
    let rows: [KeelRow; 5] = [
        (
            &["keel-owner", "keel-user"],
            Some(Role::Owner),
            Some(Some(Role::Owner)),
        ),
        (&["keel-admin"], Some(Role::Admin), Some(Some(Role::Admin))),
        (
            &["keel-user", "offline_access"],
            Some(Role::User),
            Some(Some(Role::User)),
        ),
        // keel: owner wins over admin
        (
            &["keel-admin", "keel-owner"],
            Some(Role::Owner),
            Some(Some(Role::Owner)),
        ),
        // keel: no match → User when not required, refused when required
        (&["offline_access"], None, None),
    ];
    for (roles, primary, when_required) in rows {
        let id = map_identity(&token(roles), "https://kc/realms/keel", &keel).unwrap();
        assert_eq!(id.primary_role(), primary, "{roles:?} relaxed");
        match when_required {
            Some(expected) => {
                let id = map_identity(&token(roles), "i", &required).unwrap();
                assert_eq!(id.primary_role(), expected, "{roles:?} required");
            }
            None => assert!(
                matches!(
                    map_identity(&token(roles), "i", &required),
                    Err(AuthError::NotAMember)
                ),
                "{roles:?} required → not_a_member"
            ),
        }
    }
    // keel's relaxed mode gives unmatched members `User`: with an explicit `user` list ours
    // maps them to no role at all, which `ManagementUser`/`SessionUser` still admit. Services
    // that need keel's exact behaviour leave `user` empty (every member is a user).
    let relaxed = {
        let mut c = keel;
        c.roles.user = Vec::new();
        c
    };
    let id = map_identity(&token(&["offline_access"]), "i", &relaxed).unwrap();
    assert_eq!(id.primary_role(), Some(Role::User));
}

#[test]
fn keycloak_client_preset_reads_keel_client_roles() {
    let c = claims(serde_json::json!({
        "sub": "u6",
        "realm_access": { "roles": ["owner"] },
        "resource_access": { "keel": { "roles": ["admin"] } }
    }));
    let cfg = ClaimsConfig::keycloak_client("keel");
    assert_eq!(cfg.roles.claim, "resource_access[\"keel\"].roles");
    let id = map_identity(&c, "i", &cfg).unwrap();
    assert_eq!(
        id.primary_role(),
        Some(Role::Admin),
        "realm roles are ignored"
    );
    assert!(id.has_role(Role::User));
}
