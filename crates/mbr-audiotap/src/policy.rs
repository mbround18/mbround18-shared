use crate::{Error, Result, State, Stream};

/// Apps people make calls with, as they name themselves, their program or their sandbox id.
/// A name counts when one of these is a whole word in it.
pub const CALL_APPS: &[&str] = &[
    "discord",
    "discordcanary",
    "discordptb",
    "vesktop",
    "webcord",
    "armcord",
    "legcord",
    "zoom",
    "teams",
    "slack",
    "skype",
    "skypeforlinux",
    "signal",
    "telegram",
    "whatsapp",
    "element",
    "mumble",
    "teamspeak",
    "teamspeak3",
    "ts3client",
    "jitsi",
    "linphone",
    "webex",
    "ciscocollabhost",
    "viber",
    "wire",
    "zapzap",
];

/// Whose sound to listen to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A process and the processes it started.
    Pid(u32),
    /// A stream, by [`Stream::id`].
    Stream(u64),
    /// An app, by its name, program or sandbox id, in any case.
    App(String),
}

impl Target {
    fn describe(&self) -> String {
        match self {
            Self::Pid(pid) => format!("process {pid}"),
            Self::Stream(id) => format!("stream {id}"),
            Self::App(name) => format!("app `{name}`"),
        }
    }

    fn fits(&self, stream: &Stream, parent_of: &impl Fn(u32) -> Option<u32>) -> bool {
        match self {
            Self::Stream(id) => stream.id == *id,
            Self::App(name) => stream.names().any(|n| n.eq_ignore_ascii_case(name.trim())),
            Self::Pid(pid) => {
                // Bounded: a process tree is never this deep, and a racy read could loop.
                std::iter::successors(stream.pid, |p| parent_of(*p))
                    .take(64)
                    .any(|p| p == *pid)
            }
        }
    }
}

/// Which apps may be listened to.
///
/// The default refuses [`CALL_APPS`] and any app with a microphone open. Whoever sets the
/// program up decides on more, not the agent using it.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    allowed: Vec<String>,
}

/// Leave to record one stream. Only [`Policy::choose`] gives one.
#[derive(Debug, Clone)]
pub struct Permit(Stream);

impl Permit {
    /// The stream that may be recorded.
    #[must_use]
    pub const fn stream(&self) -> &Stream {
        &self.0
    }
}

impl Policy {
    /// Also allow an app that would be refused, by its name, program or sandbox id.
    #[must_use]
    pub fn allow(mut self, app: impl Into<String>) -> Self {
        self.allowed.push(app.into());
        self
    }

    /// Whether this app may be listened to.
    #[must_use]
    pub fn allows(&self, stream: &Stream) -> bool {
        let named = |list: &str| stream.names().any(|n| n.eq_ignore_ascii_case(list.trim()));
        if self.allowed.iter().any(|a| named(a)) {
            return true;
        }
        let calls = stream.names().any(|name| {
            name.to_ascii_lowercase()
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|word| CALL_APPS.contains(&word))
        });
        !calls && !stream.uses_input
    }

    /// The one stream `target` means, if it may be recorded and can be heard.
    /// `parent_of` gives a process's parent.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`], [`Error::Refused`], [`Error::NotPlaying`], [`Error::Muted`] and
    /// [`Error::Ambiguous`].
    pub fn choose(
        &self,
        streams: &[Stream],
        target: &Target,
        parent_of: impl Fn(u32) -> Option<u32>,
    ) -> Result<Permit> {
        let found: Vec<_> = streams
            .iter()
            .filter(|s| target.fits(s, &parent_of))
            .collect();
        if let Some(refused) = found.iter().find(|s| !self.allows(s)) {
            return Err(Error::Refused(refused.app.clone()));
        }
        let first = found
            .first()
            .ok_or_else(|| Error::NotFound(target.describe()))?;
        let playing: Vec<_> = found.iter().filter(|s| s.state == State::Running).collect();
        match playing.as_slice() {
            [] => Err(Error::NotPlaying {
                what: first.label(),
                state: first.state,
            }),
            [one] if one.muted || one.volume == 0 => Err(Error::Muted(one.label())),
            [one] => Ok(Permit((**one).clone())),
            many => Err(Error::Ambiguous {
                what: target.describe(),
                streams: many.iter().map(|s| (**s).clone()).collect(),
            }),
        }
    }
}
