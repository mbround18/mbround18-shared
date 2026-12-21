//! Adopts files already on this machine into the store, without downloading anything, then
//! lists the store.
//!
//! ```text
//! # Files already in the Hugging Face cache: checked in place.
//! cargo run -p mbr-models --features download --example adopt -- z-image-turbo.toml
//! # Loose files: hard-linked in (copied across filesystems).
//! cargo run -p mbr-models --features download --example adopt -- ltx-video-13b.toml ~/models/ltx
//! ```
//!
//! The first adoption hashes every file once; later opens use the stamps.

use mbr_models::{Import, Manifest, State, Store};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(manifest) = args.first() else {
        eprintln!("usage: adopt <manifest.toml> [folder-to-import]");
        std::process::exit(2);
    };
    let m = Manifest::from_toml(&std::fs::read_to_string(manifest)?)?;
    let store = Store::builder().offline(true).finish()?;
    let started = std::time::Instant::now();
    if let Some(dir) = args.get(1) {
        let report = store.import(&m, dir, Import::Link).await?;
        for (path, why) in &report.rejected {
            eprintln!("rejected {path}: {why}");
        }
        println!(
            "{}: imported {} of {} files in {:.1?}",
            m.name,
            report.adopted.len(),
            m.files.len(),
            started.elapsed()
        );
    } else {
        drop(store.open(&m).await?);
        println!("{}: verified in place in {:.1?}", m.name, started.elapsed());
    }
    for l in store.list()? {
        let state = match &l.state {
            State::Ok => "ok".to_owned(),
            other => format!("{other:?}"),
        };
        #[allow(clippy::cast_precision_loss)]
        let gib = l.size as f64 / f64::from(1u32 << 30);
        println!(
            "  {:<24} {:<8} {gib:>7.2} GiB  {state}",
            l.name,
            l.kind.as_str()
        );
    }
    Ok(())
}
