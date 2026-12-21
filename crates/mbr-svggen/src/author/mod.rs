//! The authoring route: a language model writes the SVG, it is checked and rendered, a vision
//! model critiques the render, and the author revises it. The best-scored round wins.

use std::future::Future;
use std::sync::Arc;

use bytes::Bytes;
use tracing::Instrument;

#[cfg(feature = "author-chat")]
mod chat;
mod model;
mod prompts;

#[cfg(feature = "author-chat")]
pub use chat::{ChatCompletions, ChatCompletionsBuilder};
pub use model::{LanguageModel, Message, ModelFuture, Part, Role};
pub use prompts::SIZE_BUDGET;

use crate::policy::{Checked, VectorPolicy};
use crate::types::{
    PolicyMode, Provenance, RoundRecord, Route, SvgGeneratorInfo, SvgRequest, SvgRevision,
    VectorImage,
};
use crate::{
    CancellationToken, Result, SvgError, SvgGenerator, check_cancel, outline_text, render_png,
    traced,
};

/// Makes vector images by having a language model write them.
#[derive(Clone)]
pub struct AuthorGenerator {
    author: Arc<dyn LanguageModel>,
    critic: Arc<dyn LanguageModel>,
    rounds: Option<u8>,
}

impl std::fmt::Debug for AuthorGenerator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthorGenerator")
            .field("author", &self.author.label())
            .field("critic", &self.critic.label())
            .field("rounds", &self.rounds)
            .finish()
    }
}

impl AuthorGenerator {
    /// A generator whose author (and, unless you set one, critic) is `author`.
    pub fn builder(author: Arc<dyn LanguageModel>) -> AuthorGeneratorBuilder {
        AuthorGeneratorBuilder {
            author,
            critic: None,
            rounds: None,
        }
    }
}

/// Builds an [`AuthorGenerator`].
#[must_use]
pub struct AuthorGeneratorBuilder {
    author: Arc<dyn LanguageModel>,
    critic: Option<Arc<dyn LanguageModel>>,
    rounds: Option<u8>,
}

impl std::fmt::Debug for AuthorGeneratorBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthorGeneratorBuilder")
            .field("author", &self.author.label())
            .field("rounds", &self.rounds)
            .finish_non_exhaustive()
    }
}

impl AuthorGeneratorBuilder {
    /// A separate critic; it must accept images.
    pub fn critic(mut self, critic: Arc<dyn LanguageModel>) -> Self {
        self.critic = Some(critic);
        self
    }

    /// The rounds when a request doesn't say; requests that do win.
    pub const fn rounds(mut self, rounds: u8) -> Self {
        self.rounds = Some(rounds);
        self
    }

    /// The generator.
    #[must_use]
    pub fn finish(self) -> AuthorGenerator {
        let critic = self.critic.unwrap_or_else(|| Arc::clone(&self.author));
        AuthorGenerator {
            author: self.author,
            critic,
            rounds: self.rounds,
        }
    }
}

/// One usable round.
struct Draft {
    checked: Checked,
    preview: Bytes,
    score: f32,
    issues: Vec<String>,
}

/// What a run needs to know besides the first prompt.
struct Job<'a> {
    /// What the critic judges against.
    request: String,
    width: u32,
    height: u32,
    palette: u16,
    rounds: u8,
    policy: PolicyMode,
    cancel: &'a CancellationToken,
}

impl AuthorGenerator {
    fn models(&self) -> Vec<String> {
        let author = self.author.label();
        let critic = self.critic.label();
        if Arc::ptr_eq(&self.author, &self.critic) || author == critic {
            vec![author]
        } else {
            vec![author, critic]
        }
    }

    /// Runs the loop. `first` is the user message of round 1.
    async fn run(&self, job: Job<'_>, first: String) -> Result<VectorImage> {
        let policy = VectorPolicy::builder().mode(job.policy);
        let system = prompts::author_system(job.width, job.height, job.palette);
        let mut records = Vec::with_capacity(usize::from(job.rounds));
        let mut best: Option<(usize, Draft)> = None;
        let mut last: Option<Draft> = None;
        for round in 1..=job.rounds {
            check_cancel(job.cancel)?;
            let user = match &last {
                None => Message::user(first.clone()),
                Some(draft) => Message::user(prompts::improve(
                    &job.request,
                    draft.checked.svg.as_str(),
                    &draft.issues,
                ))
                .with_png(draft.preview.clone()),
            };
            let span = tracing::info_span!(
                "svggen.round",
                svggen.round = round,
                svggen.score = tracing::field::Empty,
                svggen.usable = tracing::field::Empty,
            );
            let draft = self
                .round(&job, &policy, vec![Message::system(system.clone()), user])
                .instrument(span.clone())
                .await?;
            span.record("svggen.usable", draft.is_some());
            let Some(draft) = draft else {
                records.push(RoundRecord {
                    round,
                    score: None,
                    usable: false,
                    bytes: 0,
                });
                continue;
            };
            span.record("svggen.score", f64::from(draft.score));
            records.push(RoundRecord {
                round,
                score: Some(draft.score),
                usable: true,
                bytes: draft.checked.svg.len(),
            });
            let index = records.len() - 1;
            // Ties go to the later round: it had the critique of the earlier one.
            if best.as_ref().is_none_or(|(_, b)| draft.score >= b.score) {
                best = Some((
                    index,
                    Draft {
                        checked: draft.checked.clone(),
                        preview: draft.preview.clone(),
                        score: draft.score,
                        issues: draft.issues.clone(),
                    },
                ));
            }
            last = Some(draft);
        }
        let (index, best) = best.ok_or(SvgError::NoValidRound)?;
        let mut provenance = Provenance::new(Route::Author);
        provenance.models = self.models();
        provenance.rounds = records;
        provenance.best_round = Some(index);
        provenance.removed = best.checked.removed;
        Ok(VectorImage {
            svg: best.checked.svg,
            preview_png: Some(best.preview),
            provenance,
        })
    }

    /// One round: write (with one retry), check, render, critique. `None` is a failed round.
    async fn round(
        &self,
        job: &Job<'_>,
        policy: &VectorPolicy,
        mut messages: Vec<Message>,
    ) -> Result<Option<Draft>> {
        let mut drafted = None;
        for attempt in 0..2 {
            let reply = race(
                job.cancel,
                self.author.complete(messages.clone(), job.cancel.clone()),
            )
            .await;
            let outcome = reply.map(|reply| {
                let checked = extract(&reply).and_then(|svg| policy.check(svg));
                (reply, checked)
            });
            let error = match outcome {
                Ok((_, Ok(checked))) => {
                    drafted = Some(checked);
                    break;
                }
                Ok((reply, Err(error))) => {
                    messages.push(Message::assistant(reply));
                    error
                }
                Err(error) => error,
            };
            match error {
                SvgError::PolicyViolation(_) if job.policy == PolicyMode::Strict => {
                    return Err(error);
                }
                SvgError::BadOutput(_)
                | SvgError::TooComplex { .. }
                | SvgError::PolicyViolation(_) => {
                    tracing::debug!(attempt, code = error.code(), "unusable document");
                    if messages.last().is_some_and(|m| m.role == Role::Assistant) {
                        messages.push(Message::user(prompts::retry(&error.to_string())));
                    }
                }
                other => return Err(other),
            }
        }
        let Some(checked) = drafted else {
            return Ok(None);
        };
        let preview = render_png(&checked.svg, job.width, job.height)?;
        check_cancel(job.cancel)?;
        let critique = race(
            job.cancel,
            self.critic.complete(
                vec![
                    Message::system(prompts::CRITIC_SYSTEM),
                    Message::user(prompts::critic_request(&job.request)).with_png(preview.clone()),
                ],
                job.cancel.clone(),
            ),
        )
        .await;
        let (score, issues) = match critique {
            Ok(text) => parse_critique(&text),
            Err(SvgError::BadOutput(_)) => (0.0, Vec::new()),
            Err(other) => return Err(other),
        };
        Ok(Some(Draft {
            checked,
            preview,
            score,
            issues,
        }))
    }

    fn finish_text(image: VectorImage, outline: bool) -> Result<VectorImage> {
        if !outline {
            return Ok(image);
        }
        let svg = outline_text(&image.svg, &VectorPolicy::default())?;
        Ok(VectorImage { svg, ..image })
    }
}

/// Waits for `work` unless `cancel` fires first.
async fn race<T>(cancel: &CancellationToken, work: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(SvgError::Cancelled),
        result = work => result,
    }
}

/// The SVG in a reply: the first fenced block holding `<svg`, else the bare `<svg>…</svg>`.
fn extract(reply: &str) -> Result<&str> {
    let mut rest = reply;
    while let Some(open) = rest.find("```") {
        let after = &rest[open + 3..];
        let body_start = after.find('\n').map_or(after.len(), |n| n + 1);
        let body = &after[body_start..];
        let Some(close) = body.find("```") else {
            break;
        };
        let block = body[..close].trim();
        if block.contains("<svg") {
            return Ok(block);
        }
        rest = &body[close + 3..];
    }
    let start = reply.find("<svg");
    let end = reply.rfind("</svg>");
    match (start, end) {
        (Some(s), Some(e)) if e > s => Ok(&reply[s..e + "</svg>".len()]),
        _ => Err(SvgError::BadOutput(
            "no SVG document in the answer".to_owned(),
        )),
    }
}

/// The score (clamped to 1–10) and issues from the critic's JSON; 0 and none when unusable.
fn parse_critique(text: &str) -> (f32, Vec<String>) {
    #[derive(serde::Deserialize)]
    struct Critique {
        score: f32,
        #[serde(default)]
        issues: Vec<String>,
    }
    let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) else {
        return (0.0, Vec::new());
    };
    if end < start {
        return (0.0, Vec::new());
    }
    match serde_json::from_str::<Critique>(&text[start..=end]) {
        Ok(c) if c.score.is_finite() => {
            let issues = c
                .issues
                .into_iter()
                .filter(|i| !i.trim().is_empty())
                .take(5)
                .collect();
            (c.score.clamp(1.0, 10.0), issues)
        }
        _ => (0.0, Vec::new()),
    }
}

impl SvgGenerator for AuthorGenerator {
    fn describe(&self) -> SvgGeneratorInfo {
        SvgGeneratorInfo::new("author", self.models())
    }

    async fn health(&self) -> Result<()> {
        self.author.health().await?;
        if !Arc::ptr_eq(&self.author, &self.critic) {
            self.critic.health().await?;
        }
        Ok(())
    }

    fn generate(
        &self,
        req: SvgRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<VectorImage>> + Send {
        traced("generate", "author", async move {
            req.validate()?;
            check_cancel(&cancel)?;
            let request = prompts::author_request(&req);
            let job = Job {
                request: request.clone(),
                width: req.width,
                height: req.height,
                palette: req.palette(),
                rounds: req
                    .rounds
                    .or(self.rounds)
                    .unwrap_or(crate::DEFAULT_ROUNDS)
                    .clamp(*crate::ROUNDS_RANGE.start(), *crate::ROUNDS_RANGE.end()),
                policy: req.policy,
                cancel: &cancel,
            };
            let image = self.run(job, request).await?;
            Self::finish_text(image, req.outline_text)
        })
    }

    fn revise(
        &self,
        rev: SvgRevision,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<VectorImage>> + Send {
        traced("revise", "author", async move {
            rev.validate()?;
            check_cancel(&cancel)?;
            let job = Job {
                request: format!("The picture, changed so that: {}", rev.instruction.trim()),
                width: rev.width,
                height: rev.height,
                palette: crate::DEFAULT_PALETTE,
                rounds: rev.rounds(),
                policy: rev.policy,
                cancel: &cancel,
            };
            self.run(
                job,
                prompts::revise(rev.instruction.trim(), rev.svg.as_str()),
            )
            .await
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn extracts_fenced_then_bare_documents() {
        let fenced = "Here:\n```svg\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>\n```\nDone";
        assert_eq!(
            extract(fenced).unwrap(),
            "<svg xmlns=\"http://www.w3.org/2000/svg\"/>"
        );
        let skip = "```json\n{}\n```\n```xml\n<svg></svg>\n```";
        assert_eq!(extract(skip).unwrap(), "<svg></svg>");
        assert_eq!(extract("so <svg><g/></svg> ok").unwrap(), "<svg><g/></svg>");
        assert_eq!(extract("no picture").unwrap_err().code(), "bad_output");
    }

    #[test]
    fn critiques_parse_or_score_zero() {
        let (score, issues) =
            parse_critique("```json\n{\"score\": 7, \"issues\": [\"a\", \" \"]}\n```");
        assert!((score - 7.0).abs() < f32::EPSILON);
        assert_eq!(issues, vec!["a".to_owned()]);
        assert!((parse_critique("{\"score\": 40}").0 - 10.0).abs() < f32::EPSILON);
        assert!(parse_critique("great job").0.abs() < f32::EPSILON);
        assert!(parse_critique("{\"verdict\": 3}").0.abs() < f32::EPSILON);
    }
}
