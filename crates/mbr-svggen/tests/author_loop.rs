//! The authoring loop with a scripted model.
#![cfg(all(feature = "author", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{ScriptedModel, critique, fenced, has_png, is_critic, scene};
use mbr_svggen::{
    AuthorGenerator, CancellationToken, PolicyMode, RemovedKind, SvgError, SvgGenerator,
    SvgRequest, testkit,
};

fn generator(model: &ScriptedModel) -> AuthorGenerator {
    AuthorGenerator::builder(Arc::new(model.clone())).finish()
}

fn req() -> SvgRequest {
    SvgRequest::new("a lighthouse at dusk", 128, 96).with_style("poster")
}

#[tokio::test]
async fn passes_the_suite() {
    testkit::run_suite(&generator(&ScriptedModel::default())).await;
}

#[tokio::test]
async fn returns_the_best_round_not_the_last() {
    let model = ScriptedModel::new([
        fenced(&scene("#111", "")),
        critique(4),
        fenced(&scene("#222", "")),
        critique(9),
        fenced(&scene("#333", "")),
        critique(6),
    ]);
    let image = generator(&model)
        .generate(req(), CancellationToken::new())
        .await
        .unwrap();
    assert!(image.svg.as_str().contains("#222"), "{}", image.svg);
    assert_eq!(image.provenance.best_round, Some(1));
    let scores: Vec<_> = image.provenance.rounds.iter().map(|r| r.score).collect();
    assert_eq!(scores, vec![Some(4.0), Some(9.0), Some(6.0)]);
    assert_eq!(image.provenance.models, vec!["scripted".to_owned()]);
    testkit::assert_vector_only(&image, "best round");
    assert_eq!(
        testkit::png_size(image.preview_png.as_ref().unwrap()),
        Some((128, 96))
    );
}

#[tokio::test]
async fn the_author_is_told_the_rules_and_the_critic_sees_the_render() {
    let model = ScriptedModel::default();
    let request = req().with_rounds(2).with_palette(6);
    generator(&model)
        .generate(request, CancellationToken::new())
        .await
        .unwrap();
    let seen = model.requests();
    let system = seen[0][0].text();
    assert!(system.contains("viewBox=\"0 0 128 96\""), "{system}");
    assert!(system.contains("at most 6 colours"), "{system}");
    assert!(system.contains("200000 bytes"), "{system}");
    assert!(seen[0][1].text().contains("a lighthouse at dusk"));
    assert!(seen[0][1].text().contains("poster"));
    assert!(is_critic(&seen[1]) && has_png(&seen[1][1]));
    // Round 2 carries the last document, its render and the critique.
    let improve = &seen[2][1];
    assert!(has_png(improve));
    assert!(improve.text().contains("issue at 5") || improve.text().contains("#8ac"));
    assert!(improve.text().contains("<g id=\"sky\">"));
}

#[tokio::test]
async fn an_answer_without_a_document_is_retried_once_with_the_error() {
    let model = ScriptedModel::new([
        "I can't draw that.".to_owned(),
        fenced(&scene("#444", "")),
        critique(7),
    ]);
    let image = generator(&model)
        .generate(req().with_rounds(1), CancellationToken::new())
        .await
        .unwrap();
    assert!(image.svg.as_str().contains("#444"));
    let retry = &model.requests()[1];
    assert_eq!(retry.len(), 4, "system, request, the bad answer, the retry");
    assert!(retry[3].text().contains("could not be used"));
}

#[tokio::test]
async fn two_bad_answers_fail_the_round_and_all_failed_is_no_valid_round() {
    let model = ScriptedModel::new(["nope".to_owned(), "<svg".to_owned()]);
    let result = generator(&model)
        .generate(req().with_rounds(1), CancellationToken::new())
        .await;
    assert_eq!(result.unwrap_err(), SvgError::NoValidRound);

    let model = ScriptedModel::new([
        "nope".to_owned(),
        "still nope".to_owned(),
        fenced(&scene("#555", "")),
        critique(3),
    ]);
    let image = generator(&model)
        .generate(req().with_rounds(2), CancellationToken::new())
        .await
        .unwrap();
    let usable: Vec<_> = image.provenance.rounds.iter().map(|r| r.usable).collect();
    assert_eq!(usable, vec![false, true]);
    assert_eq!(image.provenance.best_round, Some(1));
}

#[tokio::test]
async fn an_embedded_raster_is_removed_and_recorded_or_refused_in_strict() {
    let raster = "<image href=\"data:image/png;base64,AAAA\" width=\"4\" height=\"4\"/>";
    let model = ScriptedModel::new([fenced(&scene("#666", raster)), critique(8)]);
    let image = generator(&model)
        .generate(req().with_rounds(1), CancellationToken::new())
        .await
        .unwrap();
    assert!(!image.svg.as_str().contains("<image"));
    assert!(
        image
            .provenance
            .removed
            .iter()
            .any(|r| r.kind == RemovedKind::Element && r.name == "image")
    );

    let model = ScriptedModel::new([fenced(&scene("#666", raster))]);
    let result = generator(&model)
        .generate(
            req().with_rounds(1).with_policy(PolicyMode::Strict),
            CancellationToken::new(),
        )
        .await;
    assert_eq!(result.unwrap_err().code(), "policy_violation");
}

#[tokio::test]
async fn an_unreadable_critique_scores_zero_and_the_loop_goes_on() {
    let model = ScriptedModel::new([
        fenced(&scene("#777", "")),
        "Looks lovely!".to_owned(),
        fenced(&scene("#888", "")),
        critique(2),
    ]);
    let image = generator(&model)
        .generate(req().with_rounds(2), CancellationToken::new())
        .await
        .unwrap();
    let scores: Vec<_> = image.provenance.rounds.iter().map(|r| r.score).collect();
    assert_eq!(scores, vec![Some(0.0), Some(2.0)]);
    assert!(image.svg.as_str().contains("#888"));
}

#[tokio::test]
async fn a_separate_critic_gets_the_critiques() {
    let author = ScriptedModel::new([fenced(&scene("#999", ""))]);
    let critic = ScriptedModel {
        label: "critic",
        ..ScriptedModel::new([critique(6)])
    };
    let generator = AuthorGenerator::builder(Arc::new(author.clone()))
        .critic(Arc::new(critic.clone()))
        .finish();
    let image = generator
        .generate(req().with_rounds(1), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(author.requests().len(), 1);
    assert_eq!(critic.requests().len(), 1);
    assert_eq!(
        image.provenance.models,
        vec!["scripted".to_owned(), "critic".to_owned()]
    );
}

/// Cancels the run as soon as the critic is asked, so the next round never starts.
#[derive(Clone)]
struct CancellingCritic(CancellationToken);

impl mbr_svggen::LanguageModel for CancellingCritic {
    fn label(&self) -> String {
        "cancelling".to_owned()
    }
    fn complete(
        &self,
        _: Vec<mbr_svggen::Message>,
        _: CancellationToken,
    ) -> mbr_svggen::author::ModelFuture<'_, mbr_svggen::Result<String>> {
        Box::pin(async move {
            self.0.cancel();
            Ok(critique(5))
        })
    }
}

#[tokio::test]
async fn cancelling_between_rounds_returns_cancelled() {
    let cancel = CancellationToken::new();
    let author = ScriptedModel::default();
    let generator = AuthorGenerator::builder(Arc::new(author.clone()))
        .critic(Arc::new(CancellingCritic(cancel.clone())))
        .finish();
    let result = generator.generate(req().with_rounds(3), cancel).await;
    assert_eq!(result.unwrap_err(), SvgError::Cancelled);
    assert_eq!(author.requests().len(), 1);
}
