//! `MemoryOutbox`: keeps messages in memory for tests and local development.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mbr_health::{HealthCheck, Status};

use crate::{MailError, Mailer, Message, Result, traced};

#[derive(Debug, Default)]
struct State {
    sent: Vec<Message>,
    failures: VecDeque<MailError>,
}

/// A [`Mailer`] that delivers nothing and remembers everything. Clones share one outbox, so
/// keep a clone to read [`MemoryOutbox::sent`] after handing another to the code under test.
#[derive(Debug, Clone, Default)]
pub struct MemoryOutbox {
    state: Arc<Mutex<State>>,
}

impl MemoryOutbox {
    /// An empty outbox.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every message sent so far, in send order. Failed sends are not included.
    #[must_use]
    pub fn sent(&self) -> Vec<Message> {
        self.lock().sent.clone()
    }

    /// Make the next send fail with `error`. Calls queue: each one fails one send, in order.
    pub fn fail_next(&self, error: MailError) {
        self.lock().failures.push_back(error);
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record(&self, message: Message) -> Result<()> {
        let mut state = self.lock();
        let failure = state.failures.pop_front();
        if failure.is_none() {
            state.sent.push(message);
        }
        drop(state);
        failure.map_or(Ok(()), Err)
    }
}

impl Mailer for MemoryOutbox {
    async fn send(&self, message: Message) -> Result<()> {
        let recipients = message.recipient_count();
        traced("memory", recipients, async move { self.record(message) }).await
    }

    fn name(&self) -> &'static str {
        "memory"
    }
}

impl HealthCheck for MemoryOutbox {
    fn name(&self) -> &'static str {
        "mail"
    }

    fn check(&self) -> impl std::future::Future<Output = Status> + Send {
        std::future::ready(Status::Up)
    }
}
