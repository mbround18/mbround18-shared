use mbr_auth_providers::auth_providers;

#[auth_providers(oidc)]
pub struct Auth {
    field: u8,
}

#[auth_providers(oidc)]
pub enum Other {}

fn main() {}
