//! Prints a manifest for a Hugging Face repository at a branch (a development step: commit
//! the output next to the code that loads the model).
//!
//! ```text
//! cargo run -p mbr-models --features download --example pin -- \
//!     Tongyi-MAI/Z-Image-Turbo main z-image-turbo 'transformer/*' 'vae/*'
//! ```
//!
//! Downloads only the listing and files without an LFS hash (configs); never weights.

use mbr_models::{Manifest, Store};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [repo, branch, name, only @ ..] = args.as_slice() else {
        eprintln!("usage: pin <org/repo> <branch> <name> [path-or-glob ...]");
        std::process::exit(2);
    };
    let only: Vec<&str> = only.iter().map(String::as_str).collect();
    let store = Store::builder().finish()?;
    let manifest = Manifest::pin(&store, repo, branch, name, &only).await?;
    print!("{}", manifest.to_toml()?);
    Ok(())
}
