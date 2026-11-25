use mbr_auth_axum::{require_group, require_role};

#[require_role(client = "keel")]
async fn h() {}

#[require_group("/ops", loose)]
async fn h2() {}

#[require_role("admin")]
fn not_async() {}

fn main() {}
