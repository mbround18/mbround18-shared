//! What the tools answer: a sentence for reading, and short numbers beside it.

use std::fmt::Write as _;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use mbr_audiotap::{Analysis, Comparison, Heard, Policy, State, Stream, Verdict};
use mbr_mcp_core::result::with_structured;
use rmcp::model::{CallToolResult, ContentBlock};
use serde::Serialize;

/// Pitches and hits named in the sentence; the numbers have them all, up to `MOST_LISTED`.
const NAMED: usize = 4;
const MOST_LISTED: usize = 40;

pub(crate) trait Answer: Serialize {
    fn sentence(&self) -> String;

    fn answer(&self, picture: Option<ContentBlock>) -> CallToolResult {
        let mut result = with_structured(self.sentence(), self);
        result.content.extend(picture);
        result
    }
}

pub(crate) fn picture(png: &[u8]) -> ContentBlock {
    ContentBlock::image(STANDARD.encode(png), "image/png")
}

#[derive(Serialize)]
struct Listed {
    #[serde(flatten)]
    stream: Stream,
    /// Whether this server may listen to it.
    allowed: bool,
}

#[derive(Serialize)]
pub(crate) struct Streams {
    streams: Vec<Listed>,
}

impl Streams {
    pub(crate) fn new(streams: Vec<Stream>, policy: &Policy) -> Self {
        let streams = streams
            .into_iter()
            .map(|stream| Listed {
                allowed: policy.allows(&stream),
                stream,
            })
            .collect();
        Self { streams }
    }
}

impl Answer for Streams {
    fn sentence(&self) -> String {
        if self.streams.is_empty() {
            return "No program has a sound open.".to_owned();
        }
        let mut out = String::new();
        for Listed { stream, allowed } in &self.streams {
            let _ = write!(out, "stream {}: {}", stream.id, stream.label());
            if let Some(pid) = stream.pid {
                let _ = write!(out, ", pid {pid}");
            }
            let doing = match stream.state {
                State::Running => "playing",
                State::Idle | State::Suspended => "not playing",
                _ => "in error",
            };
            let _ = write!(out, ", {doing}, volume {}%", stream.volume);
            if stream.muted {
                out.push_str(", muted");
            }
            out.push_str(&device(stream).map_or_default(|d| format!(", {d}")));
            if !allowed {
                out.push_str(", private: may carry a call");
            }
            out.push('\n');
        }
        out.pop();
        out
    }
}

/// Why a person might not hear a stream that is playing.
fn device(stream: &Stream) -> Option<String> {
    let d = stream.device.as_ref()?;
    if d.muted {
        Some(format!("but {} is muted, so nobody hears it", d.name))
    } else if d.volume == 0 {
        Some(format!("but {} is at volume 0, so nobody hears it", d.name))
    } else {
        None
    }
}

fn round(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// Trim the numbers to what's worth reading.
fn short(mut a: Analysis) -> Analysis {
    a.pitches.truncate(MOST_LISTED);
    a.rises.truncate(MOST_LISTED);
    for v in [
        &mut a.seconds,
        &mut a.peak_dbfs,
        &mut a.rms_dbfs,
        &mut a.bands.bass,
        &mut a.bands.mid,
        &mut a.bands.treble,
        &mut a.bands.air,
    ] {
        *v = round(*v);
    }
    a.loudness_lufs = a.loudness_lufs.map(round);
    for p in &mut a.pitches {
        (p.from, p.to, p.hz, p.share) = (round(p.from), round(p.to), round(p.hz), round(p.share));
    }
    for r in &mut a.rises {
        *r = round(*r);
    }
    a
}

fn describe(a: &Analysis) -> String {
    if a.silent {
        return "only silence".to_owned();
    }
    let mut out = "sound".to_owned();
    match a.loudness_lufs {
        Some(l) => {
            let _ = write!(out, " at {l:.0} LUFS, peak {:.0} dBFS", a.peak_dbfs);
        }
        None => {
            let _ = write!(out, " with a peak of {:.0} dBFS", a.peak_dbfs);
        }
    }
    if let [only] = a.pitches.as_slice()
        && only.share > 90.0
    {
        let _ = write!(out, ", a steady {:.0} Hz tone", only.hz);
    } else if !a.pitches.is_empty() {
        let named: Vec<_> = a
            .pitches
            .iter()
            .take(NAMED)
            .map(|p| format!("{:.0} Hz at {:.1} s", p.hz, p.from))
            .collect();
        let _ = write!(out, ", strongest pitches {}", named.join(", "));
        if a.pitches.len() > NAMED {
            out.push_str(" and more");
        }
    }
    if a.clipped_samples > 0 {
        out.push_str(", distorted by clipping");
    }
    out
}

fn length(seconds: f32) -> String {
    let short = round(seconds);
    format!("{short} s")
}

#[derive(Serialize)]
pub(crate) struct Listened {
    stream: Stream,
    ended_early: bool,
    sound: Analysis,
}

impl Listened {
    pub(crate) fn new(heard: &Heard, sound: Analysis) -> Self {
        Self {
            stream: heard.stream.clone(),
            ended_early: heard.ended_early,
            sound: short(sound),
        }
    }
}

/// What to add about the stream itself, as sentences.
fn notes(stream: &Stream, ended_early: bool) -> String {
    let mut out = String::new();
    if ended_early {
        out.push_str(" It stopped before the time was up.");
    }
    if let Some(d) = device(stream) {
        let _ = write!(out, " It is playing, {d}.");
    }
    out
}

impl Answer for Listened {
    fn sentence(&self) -> String {
        format!(
            "Heard {} in {} of {}.{}",
            describe(&self.sound),
            length(self.sound.seconds),
            self.stream.label(),
            notes(&self.stream, self.ended_early),
        )
    }
}

#[derive(Serialize)]
pub(crate) struct Compared {
    stream: Stream,
    ended_early: bool,
    silent: bool,
    #[serde(flatten)]
    found: Option<Comparison>,
    /// Only the first 30 minutes of the file were compared.
    reference_cut: bool,
}

impl Compared {
    pub(crate) fn new(heard: &Heard, found: Option<Comparison>, reference_cut: bool) -> Self {
        Self {
            stream: heard.stream.clone(),
            ended_early: heard.ended_early,
            silent: found.is_none(),
            found: found.map(|c| Comparison {
                score: round(c.score),
                reference_at: c.reference_at.map(round),
                heard_at: round(c.heard_at),
                ..c
            }),
            reference_cut,
        }
    }
}

fn verdict(who: &str, found: &Comparison) -> String {
    let score = found.score;
    match found.verdict {
        Verdict::Same => {
            let at = found
                .reference_at
                .map_or_default(|at| format!(", from {} into it", length(at)));
            format!("{who} is playing this file{at} (score {score}).")
        }
        Verdict::Different => format!("{who} is playing something else (score {score})."),
        Verdict::Unsure => format!(
            "It isn't clear whether {who} is playing this file (score {score}). Listen for longer, or without other sounds in the app."
        ),
    }
}

impl Answer for Compared {
    fn sentence(&self) -> String {
        let who = self.stream.label();
        let mut out = self.found.map_or_else(
            || format!("Heard only silence from {who}, so there was nothing to compare."),
            |found| verdict(&who, &found),
        );
        if self.reference_cut {
            out.push_str(" Only the first 30 minutes of the file were compared.");
        }
        out + &notes(&self.stream, self.ended_early)
    }
}

#[derive(Serialize)]
pub(crate) struct FileSound {
    /// Only the first 5 minutes were read.
    cut: bool,
    sound: Analysis,
}

impl FileSound {
    pub(crate) fn new(sound: Analysis, cut: bool) -> Self {
        Self {
            cut,
            sound: short(sound),
        }
    }
}

impl Answer for FileSound {
    fn sentence(&self) -> String {
        let which = if self.cut {
            "The first 5 minutes have"
        } else {
            "The file has"
        };
        format!(
            "{which} {}, over {}.",
            describe(&self.sound),
            length(self.sound.seconds)
        )
    }
}
