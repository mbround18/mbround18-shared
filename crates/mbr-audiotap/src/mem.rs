use std::{collections::HashMap, time::Duration};

use crate::{AudioTap, Permit, Recording, Result, Samples, Stream};

/// Scripted streams and their sound, for tests.
#[derive(Debug, Clone, Default)]
pub struct MemTap {
    streams: Vec<(Stream, Samples)>,
    parents: HashMap<u32, u32>,
}

impl MemTap {
    /// Add a stream that plays `samples`.
    #[must_use]
    pub fn with(mut self, stream: Stream, samples: Samples) -> Self {
        self.streams.push((stream, samples));
        self
    }

    /// Say that `parent` started `child`.
    #[must_use]
    pub fn with_child(mut self, parent: u32, child: u32) -> Self {
        self.parents.insert(child, parent);
        self
    }
}

// The port is async; a script has nothing to wait for.
#[allow(clippy::unused_async_trait_impl)]
impl AudioTap for MemTap {
    async fn streams(&self) -> Result<Vec<Stream>> {
        Ok(self.streams.iter().map(|(s, _)| s.clone()).collect())
    }

    async fn record(&self, permit: &Permit, length: Duration) -> Result<Recording> {
        let all = self
            .streams
            .iter()
            .find(|(s, _)| s.id == permit.stream().id)
            .map_or_default(|(_, sound)| sound.clone());
        let samples = all.start(length);
        let ended_early = samples.length() < length;
        Ok(Recording {
            samples,
            ended_early,
        })
    }

    fn parent_of(&self, pid: u32) -> Option<u32> {
        self.parents.get(&pid).copied()
    }
}
