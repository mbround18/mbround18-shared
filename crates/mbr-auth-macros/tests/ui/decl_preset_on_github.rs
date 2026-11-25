use mbr_auth_providers::auth_providers;

#[auth_providers(github(preset = keycloak))]
pub struct Auth;

fn main() {}
