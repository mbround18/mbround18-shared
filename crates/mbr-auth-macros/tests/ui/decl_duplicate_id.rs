use mbr_auth_providers::auth_providers;

#[auth_providers(oidc, oidc)]
pub struct Auth;

fn main() {}
