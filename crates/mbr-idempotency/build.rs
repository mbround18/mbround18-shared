//! Re-run when a migration file changes (the `postgres` feature embeds `migrations/`).
#![forbid(unsafe_code)]

fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
