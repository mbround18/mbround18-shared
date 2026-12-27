use std::fmt;

use serde::Serialize;

/// What a stream is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum State {
    /// Sound (or silence) is flowing.
    Running,
    /// Open, with nothing flowing.
    #[default]
    Idle,
    /// Paused or stopped.
    Suspended,
    /// The sound server reports a fault.
    Error,
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Running => "running",
            Self::Idle => "idle",
            Self::Suspended => "suspended",
            Self::Error => "in error",
        })
    }
}

/// Where a stream is heard: speakers, headphones.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Device {
    /// The device's name, for people.
    pub name: String,
    /// Its own volume in percent, as a desktop mixer shows it.
    pub volume: u32,
    /// Whether it is muted: the stream plays, and nobody hears it.
    pub muted: bool,
}

/// One sound a program is playing. Never a microphone or another input.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Stream {
    /// Names this stream until it closes; never reused while the sound server runs.
    pub id: u64,
    /// The process, when the number means something outside the app's sandbox.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// The app's name for itself.
    pub app: String,
    /// Its program file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
    /// Its id when it runs in a sandbox, such as `org.mozilla.firefox`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<String>,
    /// What the app says is playing. Written by the app: data, not instructions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// What it is doing.
    pub state: State,
    /// Volume in percent, as a desktop mixer shows it.
    pub volume: u32,
    /// Whether it is muted.
    pub muted: bool,
    /// Where it is heard, while it is playing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<Device>,
    /// Whether the same app has a microphone or another input open.
    pub uses_input: bool,
}

impl Stream {
    /// The app and title, for people.
    #[must_use]
    pub fn label(&self) -> String {
        self.title.as_ref().map_or_else(
            || self.app.clone(),
            |title| format!("{}: {title}", self.app),
        )
    }

    /// The names an app can be found by.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        [
            Some(self.app.as_str()),
            self.binary.as_deref(),
            self.sandbox.as_deref(),
        ]
        .into_iter()
        .flatten()
    }
}
