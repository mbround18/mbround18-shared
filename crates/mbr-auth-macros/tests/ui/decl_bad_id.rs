use mbr_auth_providers::auth_providers;

#[auth_providers(oidc(name = "Key Cloak"))]
pub struct Auth;

fn main() {}
