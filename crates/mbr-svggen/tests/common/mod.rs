//! A scripted language model for the author tests.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use mbr_svggen::author::ModelFuture;
use mbr_svggen::{CancellationToken, LanguageModel, Message, Part, Result, Role};

/// A document with named layers.
pub(crate) fn scene(sky: &str, extra: &str) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 64 64\">\
<g id=\"sky\"><rect width=\"64\" height=\"40\" fill=\"{sky}\"/></g>\
<g id=\"bird-1\"><path d=\"M10 10 l4 2 l4 -2\" stroke=\"#222\" fill=\"none\"/></g>\
<g id=\"ground\"><rect y=\"40\" width=\"64\" height=\"24\" fill=\"#3a5\"/></g>{extra}</svg>"
    )
}

/// An answer holding `svg` in a fenced block.
pub(crate) fn fenced(svg: &str) -> String {
    format!("Here it is.\n```svg\n{svg}\n```")
}

/// A critique.
pub(crate) fn critique(score: u8) -> String {
    format!("{{\"score\": {score}, \"issues\": [\"issue at {score}\"]}}")
}

/// Answers from a queue, in order, and records each request. When the queue is empty it
/// answers a plain scene to authors and a score of 5 to critics.
#[derive(Clone, Default)]
pub(crate) struct ScriptedModel {
    pub(crate) replies: Arc<Mutex<VecDeque<Result<String>>>>,
    pub(crate) seen: Arc<Mutex<Vec<Vec<Message>>>>,
    pub(crate) label: &'static str,
}

impl ScriptedModel {
    pub(crate) fn new(replies: impl IntoIterator<Item = String>) -> Self {
        Self {
            replies: Arc::new(Mutex::new(replies.into_iter().map(Ok).collect())),
            label: "scripted",
            ..Self::default()
        }
    }

    pub(crate) fn requests(&self) -> Vec<Vec<Message>> {
        self.seen.lock().unwrap().clone()
    }
}

pub(crate) fn is_critic(messages: &[Message]) -> bool {
    messages
        .first()
        .is_some_and(|m| m.role == Role::System && m.text().contains("You review"))
}

pub(crate) fn has_png(message: &Message) -> bool {
    message.parts.iter().any(|p| matches!(p, Part::Png(_)))
}

impl LanguageModel for ScriptedModel {
    fn label(&self) -> String {
        self.label.to_owned()
    }

    fn complete(
        &self,
        messages: Vec<Message>,
        cancel: CancellationToken,
    ) -> ModelFuture<'_, Result<String>> {
        Box::pin(async move {
            let critic = is_critic(&messages);
            self.seen.lock().unwrap().push(messages);
            if cancel.is_cancelled() {
                return Err(mbr_svggen::SvgError::Cancelled);
            }
            let next = self.replies.lock().unwrap().pop_front();
            next.unwrap_or_else(|| {
                Ok(if critic {
                    critique(5)
                } else {
                    fenced(&scene("#8ac", ""))
                })
            })
        })
    }
}
