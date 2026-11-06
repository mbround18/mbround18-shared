//! Re-run when a migration file changes.
#![forbid(unsafe_code)]

fn main() {
    mbr_store_postgres::migrations_build_script!();
}
