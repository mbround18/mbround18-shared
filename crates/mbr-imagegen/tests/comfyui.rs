//! The `ComfyUI` adapter against a fake `ComfyUI` (US2).
#![cfg(all(feature = "comfyui", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_comfyui.rs"]
mod fake;

use std::time::Duration;

use fake::{FLOW, Fake, NO_SEED_FLOW, PNG, Script, View, dead_url};
use mbr_imagegen::workflow::Workflow;
use mbr_imagegen::{
    CancellationToken, ComfyUi, GenerateError, GenerateRequest, GeneratedImage, ImageGenerator,
    testkit,
};
use url::Url;

fn comfy_for(url: Url, flow: &str) -> ComfyUi {
    ComfyUi::builder(
        url,
        Workflow::load(flow.as_bytes(), None).unwrap(),
        "FLUX.1 [schnell] fp8",
    )
    .poll(Duration::from_millis(5), Duration::from_millis(10))
    .timeouts(Duration::from_secs(1), Duration::from_secs(5))
    .build()
    .unwrap()
}

fn comfy(fake: &Fake) -> ComfyUi {
    comfy_for(fake.url.clone(), FLOW)
}

fn req() -> GenerateRequest {
    GenerateRequest::new("a crowned stag", 1024, 1024, 1024)
        .with_negative_prompt("blurry")
        .with_seed(5)
        .with_run_label("job-1")
}

async fn generate(comfy: &ComfyUi) -> Result<GeneratedImage, GenerateError> {
    comfy.generate(req(), CancellationToken::new()).await
}

#[tokio::test]
async fn generates_through_prompt_history_and_view() {
    let fake = Fake::start(Script::Ok).await;
    let comfy = comfy(&fake);
    comfy.health().await.unwrap();
    let image = generate(&comfy).await.unwrap();
    assert_eq!(&image.bytes[..], PNG);
    assert_eq!(image.content_type, "image/png");
    assert_eq!(image.seed_used, Some(5));
    let submitted = fake.submitted().unwrap();
    assert_eq!(submitted["client_id"], "job-1");
    assert_eq!(submitted["prompt"]["6"]["inputs"]["text"], "a crowned stag");
    assert_eq!(submitted["prompt"]["7"]["inputs"]["text"], "blurry");
    assert_eq!(submitted["prompt"]["3"]["inputs"]["seed"], 5);
    let info = comfy.describe();
    assert_eq!(info.adapter, "comfyui");
    assert_eq!(info.model_label, "FLUX.1 [schnell] fp8");
    assert_eq!(
        info.workflow_fingerprint.as_deref(),
        Some(mbr_imagegen::sha256_fingerprint(FLOW.as_bytes()).as_str())
    );
}

#[tokio::test]
async fn refusals_and_failures_map_to_their_errors() {
    let fake = Fake::start(Script::NodeErrors).await;
    let e = generate(&comfy(&fake)).await.unwrap_err();
    assert!(
        matches!(&e, GenerateError::Refused(m) if m.contains("nodes 4") && m.contains("failed validation")),
        "{e:?}"
    );

    let fake = Fake::start(Script::ErrorStatus).await;
    let e = generate(&comfy(&fake)).await.unwrap_err();
    assert!(
        matches!(&e, GenerateError::Refused(m) if m.contains("deserializing")),
        "{e:?}"
    );

    let fake = Fake::start(Script::OutOfMemory).await;
    assert_eq!(
        generate(&comfy(&fake)).await,
        Err(GenerateError::OutOfMemory)
    );

    let fake = Fake::start_with(Script::Ok, View::NotAnImage, "").await;
    assert!(matches!(
        generate(&comfy(&fake)).await,
        Err(GenerateError::BadOutput(_))
    ));

    let fake = Fake::start(Script::NoImage).await;
    assert!(matches!(
        generate(&comfy(&fake)).await,
        Err(GenerateError::BadOutput(_))
    ));
}

#[tokio::test]
async fn refusal_reasons_carry_no_prompt_and_no_address() {
    for script in [Script::NodeErrors, Script::ErrorStatus] {
        let fake = Fake::start(script).await;
        let e = generate(&comfy(&fake)).await.unwrap_err();
        let host = fake.url.host_str().unwrap().to_owned();
        for shown in [e.to_string(), format!("{e:?}")] {
            assert!(!shown.contains("crowned"), "{script:?}: {shown}");
            assert!(!shown.contains(&host), "{script:?}: {shown}");
            assert!(shown.contains("[redacted]"), "{script:?}: {shown}");
        }
    }
}

#[tokio::test]
async fn a_dead_comfyui_is_unreachable_and_says_no_address() {
    let comfy = comfy_for(dead_url(), FLOW);
    assert_eq!(comfy.health().await, Err(GenerateError::Unreachable));
    let e = generate(&comfy).await.unwrap_err();
    assert_eq!(e, GenerateError::Unreachable);
    assert!(!e.to_string().contains("127.0.0.1"));
    assert!(!format!("{e:?}").contains("127.0.0.1"));
}

async fn cancel_after_a_moment(comfy: &ComfyUi) -> Result<GeneratedImage, GenerateError> {
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        stop.cancel();
    });
    comfy.generate(req(), cancel).await
}

#[tokio::test]
async fn cancel_interrupts_only_its_own_running_prompt() {
    let fake = Fake::start(Script::Running).await;
    assert_eq!(
        cancel_after_a_moment(&comfy(&fake)).await,
        Err(GenerateError::Cancelled)
    );
    assert_eq!(fake.calls(), ["prompt", "interrupt"]);
}

#[tokio::test]
async fn cancel_of_a_queued_prompt_deletes_it_and_interrupts_nothing() {
    let fake = Fake::start(Script::Queued).await;
    assert_eq!(
        cancel_after_a_moment(&comfy(&fake)).await,
        Err(GenerateError::Cancelled)
    );
    assert_eq!(fake.calls(), ["prompt", r#"queue {"delete":["p1"]}"#]);
}

#[tokio::test]
async fn cancel_with_an_unreadable_queue_sends_nothing() {
    let fake = Fake::start(Script::QueueUnreadable).await;
    assert_eq!(
        cancel_after_a_moment(&comfy(&fake)).await,
        Err(GenerateError::Cancelled)
    );
    assert_eq!(fake.calls(), ["prompt"]);
}

#[tokio::test]
async fn cancel_before_submit_sends_nothing() {
    let fake = Fake::start(Script::Ok).await;
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        comfy(&fake).generate(req(), cancel).await,
        Err(GenerateError::Cancelled)
    );
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());
}

#[tokio::test]
async fn a_path_prefix_is_kept() {
    let fake = Fake::start_with(Script::Ok, View::Png, "/comfy").await;
    assert_eq!(fake.url.path(), "/comfy");
    let comfy = comfy(&fake);
    comfy.health().await.unwrap();
    assert_eq!(&generate(&comfy).await.unwrap().bytes[..], PNG);
}

#[tokio::test]
async fn a_workflow_without_seed_reports_none() {
    let fake = Fake::start(Script::Ok).await;
    let comfy = comfy_for(fake.url.clone(), NO_SEED_FLOW);
    let image = comfy
        .generate(
            GenerateRequest::new("x", 64, 64, 1024),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(image.seed_used, None);
}

#[tokio::test]
async fn no_result_ever_exceeds_the_cap() {
    let cap = 4096_usize;
    for content_length in [true, false] {
        for len in [cap - 1, cap, cap + 1, cap + (1 << 20)] {
            let view = View::Sized {
                len,
                chunk: 1000,
                content_length,
            };
            let fake = Fake::start_with(Script::Ok, view, "").await;
            let mut request = req();
            request.max_bytes = cap as u64;
            let result = comfy(&fake)
                .generate(request, CancellationToken::new())
                .await;
            if len <= cap {
                assert_eq!(result.unwrap().bytes.len(), len, "{len} {content_length}");
            } else {
                assert!(
                    matches!(&result, Err(GenerateError::BadOutput(_))),
                    "{len} {content_length}: {result:?}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_hung_comfyui_times_out() {
    let fake = Fake::start(Script::Hang).await;
    let comfy = ComfyUi::builder(
        fake.url.clone(),
        Workflow::load(FLOW.as_bytes(), None).unwrap(),
        "x",
    )
    .poll(Duration::from_millis(5), Duration::from_millis(10))
    .timeouts(Duration::from_secs(1), Duration::from_millis(200))
    .build()
    .unwrap();
    assert_eq!(generate(&comfy).await, Err(GenerateError::Timeout));
}

#[tokio::test]
async fn only_http_addresses_are_accepted() {
    let workflow = Workflow::load(FLOW.as_bytes(), None).unwrap();
    let e = ComfyUi::new(Url::parse("ftp://host/").unwrap(), workflow, "x").unwrap_err();
    assert_eq!(e.code(), "other");
}

#[tokio::test]
async fn conformance() {
    let ok = Fake::start(Script::Ok).await;
    testkit::run_happy_path(&comfy(&ok)).await;
    let running = Fake::start(Script::Running).await;
    testkit::cancels_promptly(&comfy(&running)).await;
    assert_eq!(running.calls(), ["prompt", "interrupt"]);
    let queued = Fake::start(Script::Queued).await;
    testkit::cancels_promptly(&comfy(&queued)).await;
    assert_eq!(queued.calls(), ["prompt", r#"queue {"delete":["p1"]}"#]);
    let oom = Fake::start(Script::OutOfMemory).await;
    testkit::fails_with(&comfy(&oom), "out_of_memory").await;
    let refused = Fake::start(Script::NodeErrors).await;
    testkit::fails_with(&comfy(&refused), "workflow_refused").await;
    let dead = comfy_for(dead_url(), FLOW);
    testkit::fails_with(&dead, "generator_unreachable").await;
    testkit::health_is_down(&dead).await;
}

#[tokio::test]
async fn reference_pictures_are_refused_not_ignored() {
    let fake = Fake::start(Script::Ok).await;
    let request = req().with_references([bytes::Bytes::from_static(b"x")]);
    let result = comfy(&fake)
        .generate(request, CancellationToken::new())
        .await;
    assert_eq!(result, Err(GenerateError::Invalid("references")));
}
