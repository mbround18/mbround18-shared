use mbr_auth_providers::auth_providers;

#[auth_providers(oidc, passkeys)]
pub struct Auth;

fn main() {}
