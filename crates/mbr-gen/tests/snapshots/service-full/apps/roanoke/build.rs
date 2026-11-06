//! Re-run the build when a migration changes, so `migrate!()` embeds the current SQL.
fn main() {
    mbr_store_postgres::migrations_build_script!();
}
