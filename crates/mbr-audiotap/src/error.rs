use crate::{State, Stream};

/// `Result` with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why nothing was listened to or compared.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// No output stream belongs to the target.
    #[error("{0} has no sound output: it isn't running, or it hasn't opened one yet")]
    NotFound(String),
    /// The stream exists, but nothing is playing through it.
    #[error("{what} is not playing: its stream is {state}")]
    NotPlaying {
        /// The stream, for people.
        what: String,
        /// The stream's state.
        state: State,
    },
    /// The stream is playing, but muted or at volume 0.
    #[error("{0} is playing, but it is muted")]
    Muted(String),
    /// The target fits several playing streams.
    #[error("{what} has {} playing streams, so name one: {}", streams.len(), choices(streams))]
    Ambiguous {
        /// The target, for people.
        what: String,
        /// The streams to choose from.
        streams: Vec<Stream>,
    },
    /// A voice-call app, or one with a microphone open.
    #[error(
        "{0} may be carrying a call, so it is not recorded unless the person who set this up allows it by name"
    )]
    Refused(String),
    /// Longer than [`crate::MAX_LISTEN`], or no time at all.
    #[error("listen for more than 0 and at most {} seconds", crate::MAX_LISTEN.as_secs())]
    Length,
    /// The stream ended before anything was heard.
    #[error("{0} went away before anything was heard")]
    Gone(String),
    /// Too little sound to compare.
    #[error("not enough sound to compare: {0}")]
    TooShort(&'static str),
    /// The sound server or its tools failed.
    #[error("the sound server could not be used: {0}")]
    Backend(String),
}

fn choices(streams: &[Stream]) -> String {
    let all: Vec<_> = streams
        .iter()
        .map(|s| format!("stream {} ({})", s.id, s.label()))
        .collect();
    all.join(", ")
}
