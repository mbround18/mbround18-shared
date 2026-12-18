//! SC-005: a marker prompt and the backend address never appear in an error's `Display` or
//! `Debug`, nor in any span or event the crate emits, on any error path.
#![cfg(all(feature = "comfyui", feature = "mem"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_comfyui.rs"]
mod fake;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fake::{FLOW, Fake, Script, View, dead_url};
use mbr_imagegen::workflow::Workflow;
use mbr_imagegen::{
    CancellationToken, ComfyUi, GenerateError, GenerateRequest, ImageGenerator, MemGenerator,
};
use tracing_subscriber::fmt::format::FmtSpan;
use url::Url;

const PROMPT: &str = "MARKER-PROMPT-7f3a";
const NEGATIVE: &str = "MARKER-NEG-91c2";

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn req() -> GenerateRequest {
    GenerateRequest::new(PROMPT, 64, 64, 1024)
        .with_negative_prompt(NEGATIVE)
        .with_seed(3)
        .with_run_label("leak-test")
}

fn comfy(url: Url, request_timeout: Duration) -> ComfyUi {
    ComfyUi::builder(url, Workflow::load(FLOW.as_bytes(), None).unwrap(), "x")
        .poll(Duration::from_millis(5), Duration::from_millis(10))
        .timeouts(Duration::from_secs(1), request_timeout)
        .build()
        .unwrap()
}

async fn cancelled_after_a_moment(generator: &impl ImageGenerator) -> GenerateError {
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        stop.cancel();
    });
    generator.generate(req(), cancel).await.unwrap_err()
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one walk over every error path, kept in one place
async fn no_prompt_or_address_in_errors_or_telemetry() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_span_events(FmtSpan::FULL)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let mut errors: Vec<(String, GenerateError)> = Vec::new();
    let mut hosts: Vec<String> = Vec::new();
    let patient = Duration::from_secs(5);
    let scripts = [
        (Script::NodeErrors, View::Png),
        (Script::ErrorStatus, View::Png),
        (Script::OutOfMemory, View::Png),
        (Script::NoImage, View::Png),
        (Script::Ok, View::NotAnImage),
        (
            Script::Ok,
            View::Sized {
                len: 4096,
                chunk: 512,
                content_length: false,
            },
        ),
    ];
    for (script, view) in scripts {
        let fake = Fake::start_with(script, view, "/MARKER-PATH").await;
        hosts.push(fake.url.as_str().to_owned());
        let e = comfy(fake.url.clone(), patient)
            .generate(req(), CancellationToken::new())
            .await
            .unwrap_err();
        errors.push((format!("{script:?}"), e));
    }
    for script in [Script::Running, Script::Queued, Script::QueueUnreadable] {
        let fake = Fake::start_with(script, View::Png, "/MARKER-PATH").await;
        hosts.push(fake.url.as_str().to_owned());
        errors.push((
            format!("{script:?}"),
            cancelled_after_a_moment(&comfy(fake.url.clone(), patient)).await,
        ));
    }
    let hung = Fake::start_with(Script::Hang, View::Png, "/MARKER-PATH").await;
    hosts.push(hung.url.as_str().to_owned());
    errors.push((
        "hang".into(),
        comfy(hung.url.clone(), Duration::from_millis(150))
            .generate(req(), CancellationToken::new())
            .await
            .unwrap_err(),
    ));
    let dead = dead_url();
    hosts.push(dead.as_str().to_owned());
    let dead_comfy = comfy(dead, patient);
    errors.push((
        "dead".into(),
        dead_comfy
            .generate(req(), CancellationToken::new())
            .await
            .unwrap_err(),
    ));
    errors.push(("dead health".into(), dead_comfy.health().await.unwrap_err()));
    let mut zero = req();
    zero.width = 0;
    errors.push((
        "invalid".into(),
        dead_comfy
            .generate(zero, CancellationToken::new())
            .await
            .unwrap_err(),
    ));
    for mem in [
        MemGenerator::new().out_of_memory(),
        MemGenerator::new().unreachable(),
    ] {
        errors.push((
            "mem".into(),
            mem.generate(req(), CancellationToken::new())
                .await
                .unwrap_err(),
        ));
    }
    let mut tiny = req();
    tiny.max_bytes = 1;
    errors.push((
        "mem cap".into(),
        MemGenerator::new()
            .generate(tiny, CancellationToken::new())
            .await
            .unwrap_err(),
    ));

    let codes: std::collections::BTreeSet<_> = errors.iter().map(|(_, e)| e.code()).collect();
    assert_eq!(codes.len(), 7, "every code exercised: {codes:?}");

    let markers: Vec<String> = [PROMPT.to_owned(), NEGATIVE.to_owned(), "MARKER-PATH".into()]
        .into_iter()
        .chain(hosts.iter().map(|h| h.trim_end_matches('/').to_owned()))
        .collect();
    for (path, e) in &errors {
        for shown in [e.to_string(), format!("{e:?}")] {
            for marker in &markers {
                assert!(
                    !shown.contains(marker.as_str()),
                    "{path}: {marker} in {shown}"
                );
            }
        }
    }
    let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("imagegen.generate"), "spans were captured");
    let ours: String = log
        .lines()
        .filter(|l| l.contains("mbr_imagegen") || l.contains("imagegen."))
        .collect::<Vec<_>>()
        .join("\n");
    for marker in &markers {
        assert!(
            !ours.contains(marker.as_str()),
            "{marker} in telemetry:\n{ours}"
        );
    }
}
