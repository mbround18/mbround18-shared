use mbr_auth_axum::require_group;

#[require_group("///")]
async fn h() {}

#[require_group("/ops/ /x")]
async fn h2() {}

fn main() {}
