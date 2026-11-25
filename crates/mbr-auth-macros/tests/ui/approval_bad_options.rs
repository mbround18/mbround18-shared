use mbr_auth_axum::require_approval;

#[require_approval(window = "1h")]
async fn too_long() {}

#[require_approval(ttl = "0s")]
async fn zero_ttl() {}

#[require_approval(ttl = "5 fortnights")]
async fn bad_unit() {}

#[require_approval(body_limit = "4GB")]
async fn bad_size() {}

#[require_approval(exempt_bearer(group("/ops")))]
async fn exempt_group() {}

#[require_approval(forever)]
async fn unknown() {}

fn main() {}
