//! `GET /login?return_to=<path>`: stash a `PendingLogin` and bounce to the provider.

use axum::extract::{RawQuery, State};
use axum::response::Response;
use mbr_auth_core::csrf::safe_return_path;
use mbr_auth_core::provider::PENDING_LOGIN_TTL;
use mbr_auth_core::{Challenge, ChallengeKind, ChallengeStore as _, PendingLogin, StoreError};
use tracing::Instrument as _;

use crate::error::AuthRejection;
use crate::routes::{first, query_pairs, see_other};
use crate::state::AuthState;

pub(super) async fn login(
    State(auth): State<AuthState>,
    RawQuery(query): RawQuery,
) -> Result<Response, AuthRejection> {
    let provider_name = auth.providers.single().map_or("none", |(id, _)| id);
    let span = tracing::info_span!("auth.login", auth.provider = provider_name);
    login_inner(&auth, query.as_deref()).instrument(span).await
}

async fn login_inner(auth: &AuthState, query: Option<&str>) -> Result<Response, AuthRejection> {
    let Some((id, provider)) = auth.providers.single() else {
        return Err(AuthRejection::provider_unavailable());
    };
    let pairs = query_pairs(query);
    let mut return_to = safe_return_path(first(&pairs, "return_to").unwrap_or("/"));
    if first(&pairs, "silent") == Some("1") && !return_to.contains("silent=1") {
        return_to.push(if return_to.contains('?') { '&' } else { '?' });
        return_to.push_str("silent=1");
    }
    let now = auth.clock.now();
    let pending = PendingLogin::new(&*auth.rng, &*auth.clock, &return_to).for_provider(id);
    let payload = serde_json::to_value(&pending).map_err(|e| {
        AuthRejection::from(mbr_auth_core::AuthError::Store(StoreError::serialization(
            e,
        )))
    })?;
    let challenge = Challenge {
        id: pending.state.clone(),
        kind: ChallengeKind::OidcLogin,
        user_id: None,
        payload,
        created_at: now,
        expires_at: now + PENDING_LOGIN_TTL,
    };
    auth.challenges
        .insert(&challenge)
        .await
        .map_err(mbr_auth_core::AuthError::from)?;
    let target = provider.authorization_url(&pending);
    tracing::debug!(target: "mbr_auth", return_to = %return_to, "login started");
    Ok(see_other(target.as_str()))
}
