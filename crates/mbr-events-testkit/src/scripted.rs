//! `ScriptedHandler`: a handler that answers each delivery of an envelope with the next step of
//! a script, so a consumer loop's ack sequence can be asserted exactly.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbr_events_core::{Envelope, Event, Handler, HandlerContext, HandlerError, Outcome};
use tokio::sync::Notify;
use uuid::Uuid;

/// One scripted answer.
#[derive(Debug, Clone)]
pub enum Step {
    /// Return `Outcome::Ack`.
    Ack,
    /// Return `Outcome::Retry(delay)`.
    Retry(Option<Duration>),
    /// Return `Err(HandlerError::Permanent(reason))`.
    Permanent(&'static str),
    /// `panic!` inside the handler.
    Panic,
    /// Await the notify, then `Ack`.
    Block(Arc<Notify>),
}

/// Pops one [`Step`] per delivery.
///
/// Every envelope id gets its own copy of the script, so concurrent deliveries of different
/// events do not reorder each other's steps. Once a script is exhausted the handler answers
/// `Ack`.
#[derive(Debug, Clone, Default)]
pub struct ScriptedHandler {
    script: Vec<Step>,
    state: Arc<Mutex<State>>,
}

#[derive(Debug, Default)]
struct State {
    queues: HashMap<Uuid, VecDeque<Step>>,
    calls: Vec<(Uuid, u32)>,
}

impl ScriptedHandler {
    /// A handler following `script` for each envelope id.
    pub fn new(script: impl Into<Vec<Step>>) -> Self {
        Self {
            script: script.into(),
            state: Arc::default(),
        }
    }

    /// `(envelope id, attempt)` for every call so far, in order.
    #[must_use]
    pub fn calls(&self) -> Vec<(Uuid, u32)> {
        self.state.lock().unwrap().calls.clone()
    }

    /// Number of calls so far.
    #[must_use]
    pub fn call_count(&self) -> usize {
        self.state.lock().unwrap().calls.len()
    }

    fn next_step(&self, id: Uuid, attempt: u32) -> Option<Step> {
        let mut st = self.state.lock().unwrap();
        st.calls.push((id, attempt));
        st.queues
            .entry(id)
            .or_insert_with(|| self.script.iter().cloned().collect())
            .pop_front()
    }
}

impl<T: Event> Handler<T> for ScriptedHandler {
    async fn handle(
        &self,
        envelope: Envelope<T>,
        ctx: HandlerContext,
    ) -> Result<Outcome, HandlerError> {
        match self.next_step(envelope.id, ctx.attempt) {
            None | Some(Step::Ack) => Ok(Outcome::Ack),
            Some(Step::Retry(d)) => Ok(Outcome::Retry(d)),
            Some(Step::Permanent(why)) => Err(HandlerError::permanent(why)),
            Some(Step::Panic) => panic!("scripted panic"),
            Some(Step::Block(notify)) => {
                notify.notified().await;
                Ok(Outcome::Ack)
            }
        }
    }
}
