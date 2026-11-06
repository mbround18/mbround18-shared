//! Re-run the build when a migration file changes so `migrate!()` embeds the current SQL, and
//! hash the committed SDL into `CONTRACT_SDL_HASH` (served at `/graphql/schema-hash`).
fn main() {
    mbr_store_postgres::migrations_build_script!();
    if let Err(e) = mbr_graphql_axum::build::sdl_hash("../../packages/contracts/schema.graphql") {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
