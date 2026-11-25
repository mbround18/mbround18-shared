use mbr_auth_axum::require_role;

#[require_role("")]
async fn h() {}

fn main() {}
