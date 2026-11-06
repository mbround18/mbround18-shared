//! Migration macros shared by every adopter.

/// Emit the `cargo:rerun-if-changed=migrations` line from a `build.rs` so edited SQL files
/// re-trigger [`migrate!`](crate::migrate!).
#[macro_export]
macro_rules! migrations_build_script {
    () => {
        println!("cargo:rerun-if-changed=migrations");
    };
}

/// Embed `./migrations` (or the given path, relative to the crate root) as a
/// `static MIGRATOR: Migrator`. Works with `#[sqlx::test(migrator = "MIGRATOR")]`.
///
/// The expansion names `::sqlx`, so the calling crate needs `sqlx = { workspace = true }` as a
/// direct dependency (no features required: they unify with this crate's).
#[macro_export]
macro_rules! migrate {
    () => {
        $crate::sqlx::migrate!("./migrations")
    };
    ($path:literal) => {
        $crate::sqlx::migrate!($path)
    };
}
