//! T074: `ImpersonationLayer` headers, stripping, fail-closed and extension override.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use http::{HeaderMap, Request};
use mbr_auth_core::{Identity, Role};
use mbr_k8s_auth::{
    IMPERSONATE_GROUP, IMPERSONATE_USER, Impersonation, ImpersonationConfig, ImpersonationLayer,
    K8sAuthError, UserFrom,
};
use tower::{BoxError, Layer as _, ServiceExt as _};

type Seen = Arc<Mutex<Vec<HeaderMap>>>;

fn identity() -> Identity {
    Identity {
        subject: "u-1".to_owned(),
        issuer: "https://idp.example".to_owned(),
        email: Some("ann@example.com".to_owned()),
        display_name: None,
        roles: BTreeSet::from([Role::User, Role::Admin]),
        claims: serde_json::Map::new(),
        memberships: mbr_auth_core::Memberships::default(),
    }
}

async fn run(
    layer: &ImpersonationLayer,
    req: Request<()>,
) -> (Result<(), BoxError>, Vec<HeaderMap>) {
    let seen: Seen = Arc::default();
    let sink = seen.clone();
    let echo = tower::service_fn(move |req: Request<()>| {
        sink.lock().unwrap().push(req.headers().clone());
        std::future::ready(Ok::<_, Infallible>(()))
    });
    let svc = layer.layer(echo);
    let out = svc.oneshot(req).await;
    let headers = seen.lock().unwrap().clone();
    (out, headers)
}

fn groups(h: &HeaderMap) -> Vec<&str> {
    h.get_all(IMPERSONATE_GROUP)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect()
}

#[tokio::test]
async fn an_identity_becomes_user_and_prefixed_groups() {
    let id = identity();
    let layer =
        ImpersonationLayer::for_identity(&ImpersonationConfig::default(), Some(&id)).unwrap();
    let (out, seen) = run(&layer, Request::new(())).await;
    out.unwrap();
    let h = &seen[0];
    assert_eq!(h.get(IMPERSONATE_USER).unwrap(), id.user_id().as_str());
    assert_eq!(
        groups(h),
        ["mbr:admin", "mbr:user"],
        "roles sorted, prefixed"
    );
    assert!(h.get(IMPERSONATE_USER).unwrap().is_sensitive());
    assert!(
        h.get_all(IMPERSONATE_GROUP)
            .iter()
            .all(http::HeaderValue::is_sensitive)
    );
}

#[tokio::test]
async fn the_config_picks_the_user_field_prefix_and_extra_groups() {
    let cfg = ImpersonationConfig {
        user_from: UserFrom::Email,
        group_prefix: "oidc:".to_owned(),
        extra_groups: vec!["system:authenticated".to_owned()],
    };
    let who = cfg.from_identity(&identity()).unwrap();
    assert_eq!(who.user(), "ann@example.com");
    assert_eq!(
        who.groups().collect::<Vec<_>>(),
        ["oidc:admin", "oidc:user", "system:authenticated"]
    );
    let dbg = format!("{who:?}");
    assert!(
        dbg.contains("ann@example.com") && dbg.contains("groups: 3"),
        "{dbg}"
    );

    let subject = ImpersonationConfig {
        user_from: UserFrom::Subject,
        ..ImpersonationConfig::default()
    };
    assert_eq!(subject.from_identity(&identity()).unwrap().user(), "u-1");

    let mut no_email = identity();
    no_email.email = None;
    assert!(matches!(
        cfg.from_identity(&no_email),
        Err(K8sAuthError::InvalidIdentity)
    ));
    assert!(matches!(
        Impersonation::new("", &[]),
        Err(K8sAuthError::InvalidIdentity)
    ));
    assert!(matches!(
        Impersonation::new("ok", &["bad\nvalue".to_owned()]),
        Err(K8sAuthError::InvalidIdentity)
    ));
}

#[tokio::test]
async fn caller_supplied_impersonation_headers_are_replaced() {
    let layer = ImpersonationLayer::new(Impersonation::new("ann", &[]).unwrap());
    let mut req = Request::new(());
    req.headers_mut()
        .insert(IMPERSONATE_USER, "root".parse().unwrap());
    req.headers_mut()
        .insert(IMPERSONATE_GROUP, "system:masters".parse().unwrap());
    req.headers_mut()
        .insert("impersonate-uid", "1".parse().unwrap());
    req.headers_mut()
        .insert("impersonate-extra-scopes", "all".parse().unwrap());
    let (out, seen) = run(&layer, req).await;
    out.unwrap();
    let h = &seen[0];
    assert_eq!(h.get(IMPERSONATE_USER).unwrap(), "ann");
    assert_eq!(groups(h), [] as [&str; 0]);
    assert!(h.get("impersonate-uid").is_none());
    assert!(h.get("impersonate-extra-scopes").is_none());
}

#[tokio::test]
async fn without_a_principal_the_request_fails_closed_and_the_server_is_not_called() {
    for layer in [
        ImpersonationLayer::fail_closed(),
        ImpersonationLayer::for_identity(&ImpersonationConfig::default(), None).unwrap(),
        ImpersonationLayer::default(),
    ] {
        assert!(layer.fixed().is_none());
        let (out, seen) = run(&layer, Request::new(())).await;
        let err = out.unwrap_err();
        let err = err.downcast_ref::<K8sAuthError>().expect("K8sAuthError");
        assert!(matches!(err, K8sAuthError::NoPrincipal), "{err:?}");
        assert_eq!(err.code(), "forbidden");
        assert!(seen.is_empty(), "inner service never called");
    }
}

#[tokio::test]
async fn a_request_extension_overrides_the_fixed_identity() {
    let layer = ImpersonationLayer::new(Impersonation::new("fixed", &[]).unwrap());
    let mut req = Request::new(());
    req.extensions_mut()
        .insert(Impersonation::new("per-request", &["g".to_owned()]).unwrap());
    let (out, seen) = run(&layer, req).await;
    out.unwrap();
    assert_eq!(seen[0].get(IMPERSONATE_USER).unwrap(), "per-request");
    assert_eq!(groups(&seen[0]), ["g"]);

    // ...and lets a fail-closed layer through.
    let mut req = Request::new(());
    req.extensions_mut()
        .insert(Impersonation::new("x", &[]).unwrap());
    let (out, _) = run(&ImpersonationLayer::fail_closed(), req).await;
    out.unwrap();
}
