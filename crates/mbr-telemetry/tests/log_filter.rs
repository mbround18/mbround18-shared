//! The log filter gates every layer, the console included, under a global subscriber.
//!
//! kicad-mcp found `--log warn` ignored: the filter sat beside the console layer in one layer
//! `Vec`, whose callsite interest is the most permissive of its members. The console layer
//! wants everything, so callsites were cached as always enabled and the filter was never
//! asked. Only real events show it (`enabled!` re-asks the subscriber), and only under the
//! global subscriber, so this binary emits events into a buffer and holds exactly one test.
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::sync::{Arc, Mutex};

use mbr_telemetry::{LogSink, TelemetryConfig, init};

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_warn_filter_keeps_trace_debug_and_info_off_the_console() {
    let buffer = Buffer::default();
    let sink = buffer.clone();
    let config = TelemetryConfig::builder()
        .log_filter("warn")
        .log_sink(LogSink::Writer(Arc::new(move || Box::new(sink.clone()))))
        .finish();
    let _guard = init(config);

    tracing::trace!("trace-leaked");
    tracing::debug!("debug-leaked");
    tracing::info!("info-leaked");
    tracing::warn!("warn-kept");
    tracing::debug!(target: "my_app::db", "target-leaked");

    let out = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
    assert!(out.contains("warn-kept"), "{out}");
    assert!(
        !out.contains("leaked"),
        "events below the filter reached the console:\n{out}"
    );
}
