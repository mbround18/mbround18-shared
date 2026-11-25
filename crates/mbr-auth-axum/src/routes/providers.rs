//! `GET <prefix>/providers`: the login options a sign-in page can render.

use axum::Json;
use axum::extract::State;
use serde::Serialize;

use crate::state::AuthState;

/// One login option.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProviderEntry {
    id: String,
    name: String,
    kind: &'static str,
    login_url: String,
}

/// Registered browser providers in registration order, then passkeys when enabled.
pub(super) async fn list(State(auth): State<AuthState>) -> Json<Vec<ProviderEntry>> {
    let prefix = &auth.routes.prefix;
    let mut out: Vec<ProviderEntry> = auth
        .providers
        .iter()
        .map(|(id, p)| ProviderEntry {
            id: id.to_owned(),
            name: display_name(id),
            kind: p.name(),
            login_url: format!("{prefix}/{id}/login"),
        })
        .collect();
    if auth.has_passkeys() {
        out.push(ProviderEntry {
            id: "passkeys".to_owned(),
            name: "Passkey".to_owned(),
            kind: "passkeys",
            login_url: auth.routes.passkey_login_url(),
        });
    }
    Json(out)
}

/// A human label for well-known ids; anything else is shown as its id.
fn display_name(id: &str) -> String {
    match id {
        "keycloak" => "Keycloak",
        "github" => "GitHub",
        "discord" => "Discord",
        "google" => "Google",
        other => other,
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::display_name;

    #[test]
    fn known_ids_get_brand_names() {
        assert_eq!(display_name("github"), "GitHub");
        assert_eq!(display_name("corp-sso"), "corp-sso");
    }
}
