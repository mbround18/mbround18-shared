use mbr_auth_axum::require_approval;

#[require_approval]
fn not_async() {}

#[require_approval]
async fn generic<T: Send>(_t: T) {}

#[require_approval]
async fn impl_arg(_t: impl Send) {}

struct S;
impl S {
    #[require_approval]
    async fn method(&self) {}
}

fn main() {}
