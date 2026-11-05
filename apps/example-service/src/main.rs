//! Reference service. Grows one crate at a time as features 002–010 land; for now it only
//! proves the workspace, lints, Dockerfile and CI fit together.

fn main() {
    println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
}
