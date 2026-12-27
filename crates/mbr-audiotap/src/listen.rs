use std::{future::Future, time::Duration};

use crate::{Error, Permit, Policy, Result, Samples, Stream, Target};

/// The longest one listen may last.
pub const MAX_LISTEN: Duration = Duration::from_secs(30);

/// What an adapter recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    /// The sound.
    pub samples: Samples,
    /// Whether the stream stopped before the time was up.
    pub ended_early: bool,
}

/// A sound server: lists what programs play, and records one of them.
///
/// Adapters list and record output streams only, and keep the sound in memory.
pub trait AudioTap: Send + Sync {
    /// Every output stream there is.
    fn streams(&self) -> impl Future<Output = Result<Vec<Stream>>> + Send;

    /// Record the permitted stream, and nothing else, for `length`. When that stream closes,
    /// recording stops; it never moves on to another source.
    fn record(
        &self,
        permit: &Permit,
        length: Duration,
    ) -> impl Future<Output = Result<Recording>> + Send;

    /// A process's parent, to find sound made by a process's children.
    fn parent_of(&self, pid: u32) -> Option<u32> {
        let _ = pid;
        None
    }
}

/// One stream, and the sound it made.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// The stream as it was when listening began.
    pub stream: Stream,
    /// The sound.
    pub samples: Samples,
    /// Whether the stream stopped before the time was up.
    pub ended_early: bool,
}

/// Listen to one target for `length`.
///
/// # Errors
///
/// [`Error::Length`], everything [`Policy::choose`] refuses, [`Error::Gone`] when the stream
/// closed first, and [`Error::Backend`].
pub async fn listen<T: AudioTap>(
    tap: &T,
    policy: &Policy,
    target: &Target,
    length: Duration,
) -> Result<Heard> {
    if length.is_zero() || length > MAX_LISTEN {
        return Err(Error::Length);
    }
    let streams = tap.streams().await?;
    let permit = policy.choose(&streams, target, |pid| tap.parent_of(pid))?;
    let recording = tap.record(&permit, length).await?;
    if recording.samples.is_empty() {
        return Err(Error::Gone(permit.stream().label()));
    }
    Ok(Heard {
        stream: permit.stream().clone(),
        samples: recording.samples,
        ended_early: recording.ended_early,
    })
}
