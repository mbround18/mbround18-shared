//! Ack recording and redelivery for `Memory`.

use std::time::{Duration, SystemTime};

use super::{Inner, Pending};

/// What a handler did with a delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AckKind {
    /// Acknowledged.
    Ack,
    /// Negative-acknowledged with an optional delay.
    Nak(Option<Duration>),
    /// Terminated with a reason.
    Term(String),
    /// Deadline extended.
    Progress,
}

/// One recorded acknowledgement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AckEvent {
    /// Envelope id.
    pub id: uuid::Uuid,
    /// Attempt the handle belonged to.
    pub attempt: u32,
    /// What was called.
    pub kind: AckKind,
}

impl Inner {
    /// Redeliver pending entries selected by `due`, in stream order, bumping `attempt` and
    /// dropping entries past `max_deliver`.
    pub(super) fn redeliver(&mut self, now: SystemTime, due: impl Fn(&Pending) -> bool) {
        let names: Vec<String> = self.durables.keys().cloned().collect();
        for name in names {
            let mut selected: Vec<(uuid::Uuid, usize, u32)> = self.durables[&name]
                .pending
                .iter()
                .filter(|(_, p)| due(p))
                .map(|(id, p)| (*id, p.log_index, p.attempt))
                .collect();
            selected.sort_by_key(|(_, index, _)| *index);
            let max_deliver = self.durables[&name].max_deliver;
            for (id, index, attempt) in selected {
                let next = attempt + 1;
                if let Some(d) = self.durables.get_mut(&name) {
                    d.pending.remove(&id);
                }
                if next > max_deliver {
                    continue;
                }
                self.deliver(&name, index, next, now);
            }
        }
    }
}
