use mbr_auth_axum::{require_all, require_any};

#[require_any()]
async fn h() {}

#[require_all(role("admin"), any())]
async fn h2() {}

fn main() {}
