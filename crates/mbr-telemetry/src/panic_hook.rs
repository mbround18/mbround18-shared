//! Panic hook that records the panic as a `tracing` error before the previous hook runs (R6).

use std::any::Any;
use std::sync::Once;

static HOOK: Once = Once::new();

/// Target of the panic event.
pub(crate) const TARGET: &str = "mbr_telemetry::panic";

/// Install the hook once per process. Later calls are no-ops, so `init` may call this freely.
pub(crate) fn install_panic_hook() {
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let (file, line) = info.location().map_or(("<unknown>", 0), |location| {
                (location.file(), location.line())
            });
            let thread = std::thread::current();
            let message = payload_message(info.payload());
            let thread_name = thread.name().unwrap_or("<unnamed>");
            tracing::event!(
                target: TARGET,
                tracing::Level::ERROR,
                {
                    panic.message = message,
                    panic.file = file,
                    panic.line = line,
                    thread.name = thread_name,
                },
                "panic"
            );
            previous(info);
        }));
    });
}

fn payload_message(payload: &(dyn Any + Send)) -> &str {
    payload.downcast_ref::<&str>().copied().unwrap_or_else(|| {
        payload
            .downcast_ref::<String>()
            .map_or("<non-string panic payload>", String::as_str)
    })
}
