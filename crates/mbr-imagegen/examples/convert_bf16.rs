//! Writes a bf16 copy of a Z-Image-Turbo model directory for faster loading.
//!
//! ```text
//! cargo run --release -p mbr-imagegen --features local --example convert_bf16 -- SRC DST
//! ```
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let (Some(src), Some(dst)) = (args.next(), args.next()) else {
        eprintln!("usage: convert_bf16 SRC_MODEL_DIR DST_MODEL_DIR");
        std::process::exit(2);
    };
    let started = std::time::Instant::now();
    let report = mbr_imagegen::convert_to_bf16(src.as_ref(), dst.as_ref())?;
    println!(
        "{} tensors, {} MB in {:.0} s",
        report.tensors,
        report.bytes_written / 1_000_000,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
