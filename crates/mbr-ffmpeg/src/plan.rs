//! The ladder, poster and image command lines. Pure: no I/O.
//!
//! One ffmpeg run decodes once and `split`s into every rendition: H.264 High
//! `yuv420p`, AAC 128k (or no audio), faststart MP4. A second, short run
//! writes the poster.
//!
//! Sizes are computed here and passed to `scale` as numbers, so what a test
//! reads back from an output is exactly what the plan said.

use std::{
    ffi::OsString,
    fmt::Write as _,
    path::{Path, PathBuf},
};

use crate::{probe::Media, types::Limits};

/// `fps=30` is added when the source runs faster than this.
pub const FPS_CAP_ABOVE: f64 = 31.0;
/// The frame rate a capped source is brought down to.
pub const FPS_CAP: u32 = 30;
/// A keyframe every this many seconds.
pub const KEYFRAME_SECONDS: u32 = 2;
/// How far past the allowed duration an output may run (`-t`): 90,250 ms
/// allowed gives `-t 90.500`.
pub const OUTPUT_CAP_MARGIN_MS: u32 = 250;
/// Poster candidates darker than this average luma (of 0–255, video range)
/// make the poster try the next seek point.
pub const POSTER_MIN_YAVG: f64 = 24.0;

/// x264 presets we accept from configuration.
pub const PRESETS: &[&str] = &[
    "ultrafast",
    "superfast",
    "veryfast",
    "faster",
    "fast",
    "medium",
    "slow",
    "slower",
    "veryslow",
];

/// How to encode, from the caller's configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encoding {
    /// One of [`PRESETS`]; `faster` by default.
    pub preset: String,
    /// `-threads` for decoding and each encoder; `None` lets ffmpeg decide.
    pub threads: Option<u32>,
}

impl Default for Encoding {
    fn default() -> Self {
        Self {
            preset: "faster".into(),
            threads: None,
        }
    }
}

/// A picture size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Size {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl Size {
    /// `width` x `height`.
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// The smaller side.
    #[must_use]
    pub const fn short_side(self) -> u32 {
        if self.width < self.height {
            self.width
        } else {
            self.height
        }
    }
}

impl std::fmt::Display for Size {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

fn even(v: u32) -> u32 {
    (v / 2 * 2).max(2)
}

/// `source` scaled so its short side is at most `short_max`.
///
/// Never upscaled, both sides even, the aspect ratio kept (the long side
/// rounds to the nearest even number, as ffmpeg's `-2` does). Portrait stays
/// portrait.
#[must_use]
pub fn fit(source: Size, short_max: u32) -> Size {
    let portrait = source.width <= source.height;
    let (short, long) = if portrait {
        (source.width, source.height)
    } else {
        (source.height, source.width)
    };
    if short <= short_max {
        return Size::new(even(source.width), even(source.height));
    }
    let s = even(short_max);
    let l = (u64::from(long) * u64::from(s) + u64::from(short)) / (2 * u64::from(short)) * 2;
    // s < short, so l <= long.
    let l = u32::try_from(l).unwrap_or(u32::MAX).max(2);
    if portrait {
        Size::new(s, l)
    } else {
        Size::new(l, s)
    }
}

/// One video rendition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rung {
    /// The ladder step: its short side is at most this.
    pub ladder: u16,
    /// The output size.
    pub size: Size,
    /// x264 `-crf`.
    pub crf: u8,
    /// x264 `-maxrate`.
    pub maxrate: &'static str,
    /// x264 `-bufsize`.
    pub bufsize: &'static str,
}

impl Rung {
    /// `1080p.mp4`: the output's file name.
    #[must_use]
    pub fn file_name(&self) -> String {
        format!("{}p.mp4", self.ladder)
    }
}

/// CRF 22/22/23 with caps of 6M/3M/1.2M for 1080/720/480. A shrunken test
/// ladder takes the settings of the step at or below it.
const fn rate_control(step: u16) -> (u8, &'static str, &'static str) {
    match step {
        1080.. => (22, "6M", "12M"),
        720.. => (22, "3M", "6M"),
        _ => (23, "1200k", "2400k"),
    }
}

/// The ffmpeg `scale` (then tone-map for HDR) that brings the decoded,
/// autorotated picture to `size` in 8-bit `yuv420p`.
fn prefilter(media: &Media, size: Size) -> String {
    let scale = format!("scale={}:{}", size.width, size.height);
    let v = &media.video;
    if !v.hdr() {
        return format!("{scale},format=yuv420p");
    }
    // Only names zscale knows go into the filter graph; ffprobe's strings are
    // never pasted in unchecked.
    let transfer = match v.color_transfer.as_deref() {
        Some("smpte2084") => "smpte2084",
        _ => "arib-std-b67",
    };
    let primaries = match v.color_primaries.as_deref() {
        Some("bt709") => "bt709",
        _ => "bt2020",
    };
    let matrix = match v.color_space.as_deref() {
        Some("bt709") => "bt709",
        Some("bt2020c") => "bt2020c",
        _ => "bt2020nc",
    };
    // Scale first (cheap in 10-bit), then tone-map once.
    format!(
        "{scale},zscale=tin={transfer}:min={matrix}:pin={primaries}:rin=tv:t=linear:npl=100,\
         format=gbrpf32le,tonemap=tonemap=hable:desat=0,\
         zscale=p=bt709:t=bt709:m=bt709:r=tv:d=none,format=yuv420p"
    )
}

fn seconds(ms: u32) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

fn os(args: &[&str]) -> impl Iterator<Item = OsString> {
    args.iter()
        .map(OsString::from)
        .collect::<Vec<_>>()
        .into_iter()
}

/// Every rendition, from one ffmpeg run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LadderPlan {
    /// Largest first.
    pub rungs: Vec<Rung>,
    /// Whether outputs carry the source's first audio stream.
    pub has_audio: bool,
    /// `fps=30` for sources above 31 fps.
    pub fps_cap: bool,
    /// `-t`, so no output runs past the ceiling.
    pub max_output_ms: u32,
    /// Preset and threads.
    pub encoding: Encoding,
    prefilter: String,
}

/// The ladder for `media`: a rung per distinct size.
///
/// A step at or above the source's short side gives the source's own size, so
/// only the smallest such step is kept: a 640x360 source gets one rendition,
/// ladder 480, at 640x360. Steps above `limits.max_short_side` are dropped.
#[must_use]
pub fn ladder(media: &Media, limits: &Limits, encoding: &Encoding) -> LadderPlan {
    let source = Size::new(media.video.width, media.video.height);
    let mut steps: Vec<u16> = limits
        .ladder
        .iter()
        .copied()
        .filter(|s| *s > 0 && *s <= limits.max_short_side)
        .collect();
    steps.sort_unstable();
    steps.dedup();

    let mut rungs: Vec<Rung> = Vec::new();
    for step in steps {
        let size = fit(source, u32::from(step));
        if rungs.iter().any(|r| r.size == size) {
            continue;
        }
        let (crf, maxrate, bufsize) = rate_control(step);
        rungs.push(Rung {
            ladder: step,
            size,
            crf,
            maxrate,
            bufsize,
        });
    }
    rungs.reverse();

    let top = rungs.first().map_or(source, |r| r.size);
    LadderPlan {
        prefilter: prefilter(media, top),
        has_audio: media.has_audio,
        fps_cap: media.video.fps.is_some_and(|f| f > FPS_CAP_ABOVE),
        max_output_ms: limits.allowed_duration_ms() + OUTPUT_CAP_MARGIN_MS,
        encoding: encoding.clone(),
        rungs,
    }
}

impl LadderPlan {
    /// `[0:v:0]scale...,format=yuv420p,split=3[s0][s1][s2];[s0]setsar=1[v1080];...`
    #[must_use]
    pub fn filter_complex(&self) -> String {
        let mut pre = self.prefilter.clone();
        if self.fps_cap {
            let _ = write!(pre, ",fps={FPS_CAP}");
        }
        let top = self.rungs.first().map(|r| r.size);
        let branch = |r: &Rung| {
            if Some(r.size) == top {
                "setsar=1".to_owned()
            } else {
                format!("scale={}:{},setsar=1", r.size.width, r.size.height)
            }
        };
        if let [only] = self.rungs.as_slice() {
            return format!("[0:v:0]{pre},{}[v{}]", branch(only), only.ladder);
        }
        let n = self.rungs.len();
        let mut graph = format!("[0:v:0]{pre},split={n}");
        for i in 0..n {
            let _ = write!(graph, "[s{i}]");
        }
        for (i, r) in self.rungs.iter().enumerate() {
            let _ = write!(graph, ";[s{i}]{}[v{}]", branch(r), r.ladder);
        }
        graph
    }

    /// The whole ffmpeg argument vector. `-progress pipe:1` feeds the
    /// watchdog in [`crate::run`].
    #[must_use]
    pub fn args(&self, input: &Path, out_dir: &Path) -> Vec<OsString> {
        let mut a: Vec<OsString> = os(&[
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "error",
            "-nostats",
            "-progress",
            "pipe:1",
            "-y",
        ])
        .collect();
        let threads = self.encoding.threads.map(|t| t.to_string());
        if let Some(t) = &threads {
            a.extend(os(&["-threads", t]));
        }
        a.push("-i".into());
        a.push(input.as_os_str().to_owned());
        a.push("-filter_complex".into());
        a.push(self.filter_complex().into());

        let keyframes = format!("expr:gte(t,n_forced*{KEYFRAME_SECONDS})");
        let cap = seconds(self.max_output_ms);
        for r in &self.rungs {
            let map = format!("[v{}]", r.ladder);
            let crf = r.crf.to_string();
            a.extend(os(&[
                "-map",
                &map,
                "-c:v",
                "libx264",
                "-preset",
                &self.encoding.preset,
                "-profile:v",
                "high",
                "-pix_fmt",
                "yuv420p",
                "-x264-params",
                "aq-mode=3",
                "-force_key_frames",
                &keyframes,
                "-fps_mode",
                "vfr",
                "-crf",
                &crf,
                "-maxrate",
                r.maxrate,
                "-bufsize",
                r.bufsize,
            ]));
            if let Some(t) = &threads {
                a.extend(os(&["-threads", t]));
            }
            if self.has_audio {
                a.extend(os(&[
                    "-map", "0:a:0", "-c:a", "aac", "-b:a", "128k", "-ac", "2", "-ar", "48000",
                ]));
            } else {
                a.push("-an".into());
            }
            a.extend(os(&[
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-sn",
                "-dn",
                "-movflags",
                "+faststart",
                "-t",
                &cap,
            ]));
            a.push(out_dir.join(r.file_name()).into_os_string());
        }
        a
    }
}

/// How long a [`Entry::Dissolve`] or either half of a [`Entry::Black`] takes, at most.
const ENTRY_MS: u32 = 500;
/// How long an [`Entry::Whip`] takes, at most.
const WHIP_MS: u32 = 300;
/// How long a title takes to come and go.
const TITLE_FADE_MS: u32 = 400;

/// How a clip takes over from the one before. None of these change when anything starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Entry {
    /// At once.
    #[default]
    Cut,
    /// Out of the last frame of the clip before; the first clip of a film fades in instead.
    Dissolve,
    /// Through black: the clip before fades out, and this one in.
    Black,
    /// The camera whips round to it: the clip before is pushed out to the left in a blur. The
    /// first clip of a film just starts.
    Whip,
}

impl Entry {
    /// Whether the clip before goes on underneath while this one comes in.
    const fn overlaps(self) -> bool {
        matches!(self, Self::Dissolve | Self::Whip)
    }
}

/// A camera move made from the finished clip, by showing a changing part of it. The edges are
/// lost, up to a sixth of the picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Camera {
    /// None: the whole picture.
    #[default]
    Still,
    /// Steadily closer.
    PushIn,
    /// Steadily further away.
    PullOut,
    /// Across, from right to left.
    PanLeft,
    /// Across, from left to right.
    PanRight,
    /// From the bottom to the top.
    TiltUp,
    /// From the top to the bottom.
    TiltDown,
}

impl Camera {
    /// The filter for a clip of `frames`, with a comma in front.
    fn filter(self, frames: u64) -> String {
        // What is left out on one side at the closest, as a part of the frame.
        const PUSH: &str = "0.08";
        const PAN: &str = "0.14";
        let along = format!("min(on/{frames},1)");
        let back = format!("(1-{along})");
        // The part left out at the left, top, right and bottom.
        let [left, top, right, bottom] = match self {
            Self::Still => return String::new(),
            Self::PushIn => [(); 4].map(|()| format!("{PUSH}*{along}")),
            Self::PullOut => [(); 4].map(|()| format!("{PUSH}*{back}")),
            Self::PanLeft | Self::PanRight | Self::TiltUp | Self::TiltDown => {
                let (grows, shrinks) = (format!("{PAN}*{along}"), format!("{PAN}*{back}"));
                let half = || format!("{PAN}/2");
                match self {
                    Self::PanLeft => [shrinks, half(), grows, half()],
                    Self::PanRight => [grows, half(), shrinks, half()],
                    Self::TiltUp => [half(), shrinks, half(), grows],
                    _ => [half(), grows, half(), shrinks],
                }
            }
        };
        // Unlike zoompan and crop, this lands between pixels, so a slow move doesn't tremble.
        format!(
            ",perspective=eval=frame:interpolation=cubic:sense=source:\
             x0='W*{left}':y0='H*{top}':x1='W*(1-{right})':y1='H*{top}':\
             x2='W*{left}':y2='H*(1-{bottom})':x3='W*(1-{right})':y3='H*(1-{bottom})'"
        )
    }
}

/// How one clip is shown in a joined film.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cut {
    /// The clip's own length, before it is slowed or held.
    pub length_ms: u32,
    /// Speed as a percentage of the clip's own, 25 to 100. The frames missing from slow motion
    /// are worked out from their neighbours.
    pub speed: u32,
    /// How long the last frame is held.
    pub hold_ms: u32,
    /// A blow this long into the clip as it is shown: one white flash and a dying shake. Give
    /// [`Soundtrack::hits`] the same moment to hear it.
    pub hit_ms: Option<u32>,
    /// A picture with a transparent background, laid over the whole frame. It fades in, or
    /// lands with the blow if there is one, and fades out before the clip ends.
    pub title: Option<PathBuf>,
    /// How the clip takes over from the one before.
    pub entry: Entry,
    /// A camera move over the whole clip, holds included.
    pub camera: Camera,
}

impl Cut {
    /// A clip of `length_ms`, shown as it is.
    #[must_use]
    pub const fn new(length_ms: u32) -> Self {
        Self {
            length_ms,
            speed: 100,
            hold_ms: 0,
            hit_ms: None,
            title: None,
            entry: Entry::Cut,
            camera: Camera::Still,
        }
    }

    /// How long the clip is on screen.
    #[must_use]
    pub fn shown_ms(&self) -> u32 {
        let slowed = u64::from(self.length_ms) * 100 / u64::from(self.speed());
        u32::try_from(slowed)
            .unwrap_or(u32::MAX)
            .saturating_add(self.hold_ms)
    }

    fn speed(&self) -> u32 {
        self.speed.clamp(25, 100)
    }
}

/// Several clips cut together, one after another, into one silent MP4.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinPlan {
    /// The film's size; a clip of another shape is fitted inside it on black.
    pub size: Size,
    /// The film's frame rate.
    pub fps: u32,
    /// Preset and threads.
    pub encoding: Encoding,
    /// How each clip is shown, in order.
    pub cuts: Vec<Cut>,
}

/// A film of `cuts` at `size` (sides rounded down to even) and `fps`. Sound is dropped;
/// [`mix`] puts some on.
#[must_use]
pub fn join(size: Size, fps: u32, encoding: &Encoding, cuts: Vec<Cut>) -> JoinPlan {
    JoinPlan {
        size: Size::new((size.width & !1).max(2), (size.height & !1).max(2)),
        fps: fps.max(1),
        encoding: encoding.clone(),
        cuts,
    }
}

impl JoinPlan {
    /// The clip's length in the film's frames, at least one.
    fn frames(&self, cut: &Cut) -> u64 {
        ((u64::from(cut.shown_ms()) * u64::from(self.fps) + 500) / 1000).max(1)
    }

    fn frames_ms(&self, frames: u64) -> u32 {
        u32::try_from(frames * 1000 / u64::from(self.fps)).unwrap_or(u32::MAX)
    }

    /// When each clip starts in the film, and last, when the film ends. Clips are whole numbers
    /// of frames, so use this rather than adding up [`Cut::shown_ms`].
    #[must_use]
    pub fn starts_ms(&self) -> Vec<u32> {
        let mut at = 0;
        let mut starts = vec![0];
        for cut in &self.cuts {
            at += self.frames(cut);
            starts.push(self.frames_ms(at));
        }
        starts
    }

    /// How many frames clip `i` takes to come in, when it doesn't just cut.
    fn entry_frames(&self, i: usize) -> u64 {
        let half = |cut: &Cut| self.frames(cut) / 2;
        let before = i.checked_sub(1).map_or(u64::MAX, |b| half(&self.cuts[b]));
        let longest = if self.cuts[i].entry == Entry::Whip {
            WHIP_MS
        } else {
            ENTRY_MS
        };
        (u64::from(longest) * u64::from(self.fps) / 1000)
            .min(half(&self.cuts[i]))
            .min(before)
            .max(1)
    }

    /// Clip `i` on its own, up to its label `[c{i}]`; a title is input `title`.
    fn clip(&self, i: usize, title: usize) -> String {
        let Size { width, height } = self.size;
        let (cut, fps) = (&self.cuts[i], self.fps);
        let shown = self.frames(cut);
        let next = self.cuts.get(i + 1).map(|next| next.entry);
        // The next clip comes in over this one's last frame, which goes on underneath.
        let tail = if next.is_some_and(Entry::overlaps) {
            self.entry_frames(i + 1)
        } else {
            0
        };
        let mut graph = format!(
            "[{i}:v:0]scale={width}:{height}:force_original_aspect_ratio=decrease,\
             pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,setsar=1,setpts=PTS-STARTPTS"
        );
        // Writing to a String can't fail.
        if cut.speed() < 100 {
            let _ = write!(
                graph,
                ",setpts=PTS*100/{},minterpolate=fps={fps}:mi_mode=mci:mc_mode=aobmc:vsbmc=1",
                cut.speed()
            );
        }
        let _ = write!(
            graph,
            ",fps={fps},format=yuv420p,tpad=stop=-1:stop_mode=clone"
        );
        graph.push_str(&cut.camera.filter(shown + tail));
        if let Some(hit) = cut.hit_ms {
            // A little larger than the frame, so there is something to shake into view.
            let (wide, high) = ((width + width / 16) & !1, (height + height / 16) & !1);
            let at = seconds(hit);
            let _ = write!(
                graph,
                ",scale={wide}:{high},crop={width}:{height}:\
                 x='(iw-ow)/2*(1+gte(t,{at})*exp(-5*(t-{at}))*sin(71*(t-{at})))':\
                 y='(ih-oh)/2*(1+gte(t,{at})*exp(-5*(t-{at}))*cos(89*(t-{at})))',setsar=1,\
                 eq=eval=frame:brightness='if(gte(t,{at}),0.85*exp(-9*(t-{at})),0)'"
            );
        }
        if cut.title.is_some() {
            let end = self.frames_ms(shown);
            let (start, come) = cut
                .hit_ms
                .map_or((TITLE_FADE_MS, TITLE_FADE_MS), |hit| (hit, 80));
            let _ = write!(
                graph,
                "[b{i}];[{title}:v:0]scale={width}:{height},format=rgba,\
                 fade=t=in:st={}:d={}:alpha=1,fade=t=out:st={}:d={}:alpha=1[t{i}];\
                 [b{i}][t{i}]overlay=eof_action=pass,format=yuv420p",
                seconds(start.min(end / 3)),
                seconds(come),
                seconds(end.saturating_sub(TITLE_FADE_MS * 3 / 2)),
                seconds(TITLE_FADE_MS),
            );
        }
        let _ = write!(graph, ",trim=end_frame={}", shown + tail);
        if cut.entry == Entry::Black || (i == 0 && cut.entry == Entry::Dissolve) {
            let _ = write!(graph, ",fade=t=in:s=0:n={}", self.entry_frames(i));
        }
        if next == Some(Entry::Black) {
            let frames = self.entry_frames(i + 1);
            let _ = write!(graph, ",fade=t=out:s={}:n={frames}", shown - frames);
        }
        let _ = write!(graph, "[c{i}];");
        graph
    }

    /// The filter graph: the clips are the first inputs, then the titles in the clips' order.
    #[must_use]
    pub fn filter_complex(&self) -> String {
        let clips = self.cuts.len();
        let mut graph = String::new();
        let mut title = clips;
        for (i, cut) in self.cuts.iter().enumerate() {
            graph.push_str(&self.clip(i, title));
            title += usize::from(cut.title.is_some());
        }
        // Clips that overlap become one part; the parts are cut together.
        let mut parts: Vec<String> = Vec::new();
        let mut so_far = 0;
        for (i, cut) in self.cuts.iter().enumerate() {
            match parts.last_mut() {
                Some(part) if cut.entry.overlaps() => {
                    let frames = self.entry_frames(i);
                    let (slide, blur) = if cut.entry == Entry::Whip {
                        let blur = format!(
                            ",gblur=sigma={}:sigmaV=0.1:enable='between(t,{},{})'",
                            (self.size.width / 24).max(1),
                            self.frames_s(so_far),
                            self.frames_s(so_far + frames),
                        );
                        ("slideleft", blur)
                    } else {
                        ("fade", String::new())
                    };
                    let _ = write!(
                        graph,
                        "[{part}][c{i}]xfade=transition={slide}:duration={}:offset={}{blur}[x{i}];",
                        self.frames_s(frames),
                        self.frames_s(so_far),
                    );
                    *part = format!("x{i}");
                }
                _ => {
                    parts.push(format!("c{i}"));
                    so_far = 0;
                }
            }
            so_far += self.frames(cut);
        }
        for part in &parts {
            let _ = write!(graph, "[{part}]");
        }
        let _ = write!(graph, "concat=n={}:v=1:a=0[film]", parts.len());
        graph
    }

    /// Frames as seconds, finely enough to land on the frame.
    fn frames_s(&self, frames: u64) -> String {
        let micros = frames * 1_000_000 / u64::from(self.fps);
        format!("{}.{:06}", micros / 1_000_000, micros % 1_000_000)
    }

    /// The whole ffmpeg argument vector, joining `clips` in order into `output`. There must be
    /// a clip for every cut.
    #[must_use]
    pub fn args(&self, clips: &[PathBuf], output: &Path) -> Vec<OsString> {
        let mut a: Vec<OsString> = os(&[
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "error",
            "-nostats",
            "-progress",
            "pipe:1",
            "-y",
        ])
        .collect();
        for clip in clips {
            // One decoder thread for each clip: by default every one starts a thread and keeps
            // a picture for each core, and a film can have a hundred clips.
            a.extend(os(&["-threads", "1", "-i"]));
            a.push(clip.as_os_str().to_owned());
        }
        for cut in &self.cuts {
            let Some(title) = &cut.title else { continue };
            // A still, repeated for as long as its clip and a dissolve out of it can last.
            a.extend(os(&[
                "-f",
                "image2",
                "-pattern_type",
                "none",
                "-loop",
                "1",
                "-framerate",
                &self.fps.to_string(),
                "-t",
                &seconds(cut.shown_ms().saturating_add(2 * ENTRY_MS)),
                "-i",
            ]));
            a.push(title.as_os_str().to_owned());
        }
        a.extend(os(&[
            "-filter_complex",
            &self.filter_complex(),
            "-map",
            "[film]",
            "-c:v",
            "libx264",
            "-preset",
            &self.encoding.preset,
            "-profile:v",
            "high",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            "18",
        ]));
        if let Some(t) = self.encoding.threads {
            a.extend(os(&["-threads", &t.to_string()]));
        }
        a.extend(os(&[
            "-an",
            "-map_metadata",
            "-1",
            "-movflags",
            "+faststart",
        ]));
        a.push(output.as_os_str().to_owned());
        a
    }
}

/// The audio containers taken for a soundtrack, as ffmpeg's `-format_whitelist`. Playlists
/// (HLS, concat) are left out: they can name other files on the machine.
pub const SOUND_CONTAINERS: &str = "wav,mp3,flac,ogg,aac,mov,matroska,aiff";

/// Something said at a moment in a film.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The recording.
    pub path: PathBuf,
    /// When it starts.
    pub at_ms: u32,
}

/// A sound that goes on in the background, made by ffmpeg, so there is no file to license.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bed {
    /// Steady rain.
    Rain,
    /// Gusts of wind.
    Wind,
    /// A crackling fire.
    Fire,
    /// An engine idling.
    Engine,
    /// The hum of neon and machines.
    Hum,
}

impl Bed {
    /// The source and its filters, without a length. All come out about equally loud.
    const fn source(self) -> &'static str {
        match self {
            Self::Rain => {
                "anoisesrc=c=pink:r=48000:a=0.5:seed=7,highpass=f=500,lowpass=f=9000,volume=-5dB"
            }
            Self::Wind => {
                "anoisesrc=c=brown:r=48000:a=0.8:seed=11,highpass=f=120,lowpass=f=700,\
                 tremolo=f=0.17:d=0.8,volume=-4dB"
            }
            Self::Fire => {
                "aevalsrc=s=48000:exprs='0.04*(2*random(0)-1)\
                 +0.9*gt(random(1),0.9998)*(2*random(2)-1)',lowpass=f=5000,volume=6dB"
            }
            // Four cylinders firing a little unevenly.
            Self::Engine => {
                "aevalsrc=s=48000:exprs='(0.75+0.25*sin(2*PI*7.1*t))*(0.5*sin(2*PI*28*t)\
                 +0.5*sin(2*PI*56*t+0.4*sin(2*PI*14*t))+0.35*sin(2*PI*84*t)\
                 +0.25*sin(2*PI*140*t))+0.12*(2*random(0)-1)',lowpass=f=600,volume=-17dB"
            }
            Self::Hum => {
                "aevalsrc=s=48000:exprs='0.4*sin(2*PI*60*t)+0.4*sin(2*PI*120.3*t)\
                 +0.2*sin(2*PI*180*t)+0.1*sin(2*PI*359.6*t)',volume=-21dB"
            }
        }
    }
}

/// A [`Bed`] under a part of a film.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ambience {
    /// What is heard.
    pub bed: Bed,
    /// When it comes in.
    pub from_ms: u32,
    /// When it has gone.
    pub to_ms: u32,
}

/// One short sound, made by ffmpeg.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// A switch or a latch.
    Click,
    /// Something quick going past.
    Whoosh,
    /// An engine revving up.
    Engine,
    /// Two electronic beeps.
    Beep,
    /// Thunder.
    Thunder,
}

impl Effect {
    const fn source(self) -> &'static str {
        match self {
            Self::Click => {
                "aevalsrc=d=0.2:s=48000:exprs='(2*random(0)-1)*(0.7*exp(-350*t)\
                 +0.9*gte(t,0.07)*exp(-250*(t-0.07)))+0.3*sin(2*PI*2100*t)*exp(-120*t)',\
                 highpass=f=700"
            }
            Self::Whoosh => {
                "anoisesrc=d=0.7:c=pink:r=48000:a=1:seed=5,highpass=f=250,lowpass=f=3500,\
                 afade=t=in:d=0.18,afade=t=out:st=0.2:d=0.5,volume=7dB"
            }
            // From 30 Hz to 95 and half way back.
            Self::Engine => {
                "aevalsrc=d=2.4:s=48000:exprs='st(0,2*PI*(62*t-15*sin(2.2*t)));\
                 (0.35*sin(ld(0))+0.35*sin(2*ld(0))+0.25*sin(3*ld(0))+0.2*sin(5*ld(0))\
                 +0.1*(2*random(1)-1))',lowpass=f=1200,afade=t=in:d=0.1,afade=t=out:st=1.4:d=1,volume=-6dB"
            }
            Self::Beep => {
                "aevalsrc=d=0.4:s=48000:exprs='0.35*sin(2*PI*1320*t)\
                 *(between(t,0,0.09)+between(t,0.17,0.26))',lowpass=f=5000,volume=-6dB"
            }
            Self::Thunder => {
                "anoisesrc=d=4:c=brown:r=48000:a=1:seed=3,lowpass=f=260,volume=8dB,\
                 tremolo=f=2.3:d=0.5,afade=t=in:d=0.05,afade=t=out:st=0.4:d=3.6:curve=qsin,volume=-3dB"
            }
        }
    }
}

/// An [`Effect`] at a moment in a film.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cue {
    /// What is heard.
    pub effect: Effect,
    /// When it starts.
    pub at_ms: u32,
}

/// What a film sounds like.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Soundtrack {
    /// Repeated or cut to the film's length.
    pub music: Option<PathBuf>,
    /// Spoken over the music, which dips underneath.
    pub lines: Vec<Line>,
    /// When a blow lands: a deep boom with a crack at the front, made by ffmpeg.
    pub hits: Vec<u32>,
    /// Under everything; it dips under the lines as the music does.
    pub ambience: Vec<Ambience>,
    /// Over everything.
    pub effects: Vec<Cue>,
}

impl Soundtrack {
    /// Whether there is nothing to hear.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.music.is_none()
            && self.lines.is_empty()
            && self.hits.is_empty()
            && self.ambience.is_empty()
            && self.effects.is_empty()
    }
}

/// How sound is put on a finished film. The picture is copied as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixPlan {
    /// The film's length, which the sound is cut or padded to.
    pub length_ms: u32,
    /// How long the music takes to come in.
    pub fade_in_ms: u32,
    /// How long the music takes to go out.
    pub fade_out_ms: u32,
}

/// Sound for a film of `length_ms`: music fades in over 1 s and out over 2.5 s, or over a
/// quarter of a film too short for that.
#[must_use]
pub fn mix(length_ms: u32) -> MixPlan {
    MixPlan {
        length_ms,
        fade_in_ms: (length_ms / 4).min(1000),
        fade_out_ms: (length_ms / 4).min(2500),
    }
}

/// loudnorm's own timestamps would undo adelay, so they are counted again.
const SHAPE: &str =
    "aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,asetpts=N/SR/TB";

/// The beds as `[a0]`, `[a1]`…, each fading in and out where it starts and ends.
fn beds(ambience: &[Ambience]) -> String {
    let mut graph = String::new();
    for (
        i,
        Ambience {
            bed,
            from_ms,
            to_ms,
        },
    ) in ambience.iter().enumerate()
    {
        let length = to_ms.saturating_sub(*from_ms).max(1);
        let fade = (length / 4).min(600);
        // Writing to a String can't fail.
        let _ = write!(
            graph,
            "{},atrim=0:{},{SHAPE},afade=t=in:d={fade},afade=t=out:st={}:d={fade},\
             adelay=delays={from_ms}:all=1,asetpts=N/SR/TB[a{i}];",
            bed.source(),
            seconds(length),
            seconds(length - fade),
            fade = seconds(fade),
        );
    }
    graph
}

impl MixPlan {
    /// The filter graph: the film is input 0, then the music if there is any, then the lines.
    #[must_use]
    pub fn filter_complex(&self, sound: &Soundtrack) -> String {
        // A tone falling from 160 Hz to 40 with its octave for small speakers, and noise.
        const BOOM: &str = "aevalsrc=d=2:s=48000:exprs='\
            0.75*exp(-3*t)*sin(2*PI*(40*t+13*(1-exp(-9*t))))\
            +0.3*exp(-6*t)*sin(4*PI*(40*t+13*(1-exp(-9*t))))\
            +0.4*exp(-30*t)*(2*random(0)-1)'";
        let length = seconds(self.length_ms);
        let mut graph = String::new();
        // Writing to a String can't fail.
        if sound.music.is_some() {
            let _ = write!(
                graph,
                "[1:a:0]atrim=0:{length},asetpts=PTS-STARTPTS,loudnorm=I=-20:TP=-2:LRA=11,{SHAPE},\
                 afade=t=in:d={},afade=t=out:st={}:d={}[music];",
                seconds(self.fade_in_ms),
                seconds(self.length_ms.saturating_sub(self.fade_out_ms)),
                seconds(self.fade_out_ms),
            );
        }
        let first = 1 + usize::from(sound.music.is_some());
        for (i, line) in sound.lines.iter().enumerate() {
            let _ = write!(
                graph,
                "[{}:a:0]asetpts=PTS-STARTPTS,loudnorm=I=-16:TP=-1.5:LRA=11,{SHAPE},\
                 adelay=delays={}:all=1,asetpts=N/SR/TB[l{i}];",
                first + i,
                line.at_ms
            );
        }
        if !sound.lines.is_empty() {
            for i in 0..sound.lines.len() {
                let _ = write!(graph, "[l{i}]");
            }
            let _ = write!(
                graph,
                "amix=inputs={}:normalize=0:duration=longest,apad,atrim=0:{length}[voice];",
                sound.lines.len()
            );
        }
        for (i, at) in sound.hits.iter().enumerate() {
            let _ = write!(
                graph,
                "{BOOM},{SHAPE},adelay=delays={at}:all=1,asetpts=N/SR/TB[h{i}];"
            );
        }
        for (i, Cue { effect, at_ms }) in sound.effects.iter().enumerate() {
            let _ = write!(
                graph,
                "{},{SHAPE},adelay=delays={at_ms}:all=1,asetpts=N/SR/TB[e{i}];",
                effect.source()
            );
        }
        graph.push_str(&beds(&sound.ambience));
        let mut under: Vec<String> = Vec::new();
        under.extend(sound.music.is_some().then(|| "[music]".into()));
        under.extend((0..sound.ambience.len()).map(|i| format!("[a{i}]")));
        let mut heard = match (under.len(), sound.lines.is_empty()) {
            (0, false) => vec!["[voice]".into()],
            (_, true) => under,
            (count, false) => {
                let mut back = under.concat();
                if count > 1 {
                    let _ = write!(
                        graph,
                        "{back}amix=inputs={count}:normalize=0:duration=longest,apad,atrim=0:{length}[back];"
                    );
                    back = "[back]".into();
                }
                let _ = write!(
                    graph,
                    "[voice]asplit[say][key];\
                     {back}[key]sidechaincompress=threshold=0.02:ratio=8:attack=80:release=600[under];"
                );
                vec!["[under]".into(), "[say]".into()]
            }
        };
        heard.extend((0..sound.hits.len()).map(|i| format!("[h{i}]")));
        heard.extend((0..sound.effects.len()).map(|i| format!("[e{i}]")));
        let _ = write!(
            graph,
            "{}amix=inputs={}:normalize=0:duration=longest",
            heard.concat(),
            heard.len()
        );
        // The end is padded, so music that couldn't be repeated doesn't leave the track short.
        let _ = write!(
            graph,
            ",alimiter=limit=0.95:level=disabled,apad,atrim=0:{length}[sound]"
        );
        graph
    }

    /// The whole ffmpeg argument vector, putting `sound` on `film` as `output`.
    #[must_use]
    pub fn args(&self, film: &Path, sound: &Soundtrack, output: &Path) -> Vec<OsString> {
        let mut a: Vec<OsString> = os(&[
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "error",
            "-nostats",
            "-progress",
            "pipe:1",
            "-y",
            "-i",
        ])
        .collect();
        a.push(film.as_os_str().to_owned());
        if let Some(music) = &sound.music {
            a.extend(os(&[
                "-stream_loop",
                "-1",
                "-format_whitelist",
                SOUND_CONTAINERS,
                "-i",
            ]));
            a.push(music.as_os_str().to_owned());
        }
        for line in &sound.lines {
            a.extend(os(&["-format_whitelist", SOUND_CONTAINERS, "-i"]));
            a.push(line.path.as_os_str().to_owned());
        }
        a.extend(os(&[
            "-filter_complex",
            &self.filter_complex(sound),
            "-map",
            "0:v:0",
            "-map",
            "[sound]",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-movflags",
            "+faststart",
        ]));
        a.push(output.as_os_str().to_owned());
        a
    }
}

/// The poster: one frame, from the first seek point bright enough.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PosterPlan {
    /// The poster's size.
    pub size: Size,
    /// Where to look, in order: `max(1 s, 10%)`, then 25%, 50% and 75%.
    pub seeks_ms: Vec<u32>,
    /// Threads (the preset is unused for stills).
    pub encoding: Encoding,
    prefilter: String,
}

/// The poster for `media`, at `limits.poster_short_side` or the source's own
/// size if smaller.
#[must_use]
pub fn poster(media: &Media, limits: &Limits, encoding: &Encoding) -> PosterPlan {
    let size = fit(
        Size::new(media.video.width, media.video.height),
        u32::from(limits.poster_short_side),
    );
    PosterPlan {
        size,
        seeks_ms: seek_points(media.duration_ms),
        encoding: encoding.clone(),
        prefilter: prefilter(media, size),
    }
}

/// `max(1 s, 10%)`, then 25/50/75%. A first point within half a second of the
/// end becomes 0; an unknown duration looks only at 1 s.
#[must_use]
pub fn seek_points(duration_ms: u32) -> Vec<u32> {
    let d = duration_ms;
    let mut first = (d / 10).max(1000);
    if d > 0 && first + 500 > d {
        first = 0;
    }
    let mut points = vec![first];
    if d > 0 {
        for pct in [25, 50, 75] {
            // pct < 100, so this is below d.
            let p = u32::try_from(u64::from(d) * pct / 100).unwrap_or(d);
            if !points.contains(&p) {
                points.push(p);
            }
        }
    }
    points
}

impl PosterPlan {
    /// The filter graph: scale (and tone-map), pick a representative frame,
    /// measure its brightness onto stderr, JPEG.
    #[must_use]
    pub fn filter(&self) -> String {
        format!(
            "{},thumbnail=n=30,setsar=1,signalstats,\
             metadata=mode=print:key=lavfi.signalstats.YAVG:file='pipe\\:2',format=yuvj420p",
            self.prefilter
        )
    }

    /// ffmpeg arguments for the candidate at `seek_ms`, written to `output`.
    /// No EXIF, no metadata, bit-exact.
    #[must_use]
    pub fn args(&self, seek_ms: u32, input: &Path, output: &Path) -> Vec<OsString> {
        let mut a: Vec<OsString> =
            os(&["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]).collect();
        if let Some(t) = self.encoding.threads {
            a.extend(os(&["-threads", &t.to_string()]));
        }
        a.extend(os(&["-ss", &seconds(seek_ms), "-i"]));
        a.push(input.as_os_str().to_owned());
        a.extend(os(&[
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &self.filter(),
            "-frames:v",
            "1",
            "-q:v",
            "3",
            "-map_metadata",
            "-1",
            "-fflags",
            "+bitexact",
            "-flags:v",
            "+bitexact",
            "-f",
            "image2",
        ]));
        a.push(output.as_os_str().to_owned());
        a
    }
}

/// What a still image becomes: named renditions and the smallest source
/// taken.
///
/// Every rendition shares the first one's aspect ratio; [`image`] trims the
/// crop to it. [`ImageSpec::avatar`] and [`ImageSpec::banner`] are ready-made
/// specs; build your own with [`ImageSpec::new`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImageSpec {
    /// The renditions, largest first, by the name they are stored and served
    /// under (`512`, `1500x500`...). Each is written as `<name>.webp`.
    pub renditions: Vec<(String, Size)>,
    /// The smallest source taken; [`ImageSpec::fits`] is false below it.
    pub minimum: Size,
}

impl ImageSpec {
    /// A spec from `(name, size)` pairs, largest first, and a minimum source
    /// size.
    pub fn new<N: Into<String>>(
        renditions: impl IntoIterator<Item = (N, Size)>,
        minimum: Size,
    ) -> Self {
        Self {
            renditions: renditions
                .into_iter()
                .map(|(n, size)| (n.into(), size))
                .collect(),
            minimum,
        }
    }

    /// A square profile picture: `512` (512x512) and `128` (128x128), from a
    /// source at least 256x256.
    #[must_use]
    pub fn avatar() -> Self {
        Self::new(
            [("512", Size::new(512, 512)), ("128", Size::new(128, 128))],
            Size::new(256, 256),
        )
    }

    /// A 3:1 header: `1500x500` and `750x250`, from a source at least
    /// 1200x400.
    #[must_use]
    pub fn banner() -> Self {
        Self::new(
            [
                ("1500x500", Size::new(1500, 500)),
                ("750x250", Size::new(750, 250)),
            ],
            Size::new(1200, 400),
        )
    }

    /// Whether `source` is at least [`Self::minimum`] each way.
    #[must_use]
    pub const fn fits(&self, source: Size) -> bool {
        source.width >= self.minimum.width && source.height >= self.minimum.height
    }

    /// Width over height of every rendition, in lowest terms: the first
    /// rendition's. `None` when there are no renditions or it has a zero side.
    fn aspect(&self) -> Option<(u32, u32)> {
        let (_, first) = self.renditions.first()?;
        if first.width == 0 || first.height == 0 {
            return None;
        }
        let g = gcd(first.width, first.height);
        Some((first.width / g, first.height / g))
    }
}

const fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// The part of the source the person chose, as fractions of its width and
/// height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    /// Left edge, 0 to 1.
    pub x: f64,
    /// Top edge, 0 to 1.
    pub y: f64,
    /// Width, 0 to 1.
    pub w: f64,
    /// Height, 0 to 1.
    pub h: f64,
}

impl Crop {
    /// The whole source.
    pub const FULL: Self = Self {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    };

    /// Whether this is a crop inside the picture: `x, y >= 0`, `w, h > 0`,
    /// `x + w <= 1`, `y + h <= 1`, all finite. [`image`] clamps any crop, so
    /// this is for refusing a bad one up front.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let unit = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
        unit(self.x)
            && unit(self.y)
            && unit(self.w)
            && unit(self.h)
            && self.w > 0.0
            && self.h > 0.0
            && self.x + self.w <= 1.0 + 1e-9
            && self.y + self.h <= 1.0 + 1e-9
    }
}

/// A pixel rectangle in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// One ffmpeg run from a still to every rendition of an [`ImageSpec`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePlan {
    /// The crop in source pixels, already at the renditions' aspect.
    pub crop: Rect,
    /// From the spec, largest first.
    pub renditions: Vec<(String, Size)>,
    /// Threads (the preset is unused for stills).
    pub encoding: Encoding,
}

/// Pixel offsets and sizes from fractional ones.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "floored, non-negative and no larger than the source's u32 sides"
)]
const fn px(v: f64) -> u32 {
    v as u32
}

/// The plan for a `source` of the given size. The crop is clamped to the
/// source, then trimmed about its centre to the spec's aspect ratio, so a
/// sloppy crop from a browser still gives the planned sizes.
#[must_use]
pub fn image(spec: &ImageSpec, source: Size, crop: Crop, encoding: &Encoding) -> ImagePlan {
    let unit = |v: f64| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let (sw, sh) = (f64::from(source.width), f64::from(source.height));
    let x0 = unit(crop.x) * sw;
    let y0 = unit(crop.y) * sh;
    let w = (unit(crop.w) * sw).min(sw - x0).max(1.0);
    let h = (unit(crop.h) * sh).min(sh - y0).max(1.0);
    let (cw, ch) = match spec.aspect() {
        Some((aw, ah)) => {
            let (aw, ah) = (f64::from(aw), f64::from(ah));
            if w * ah > h * aw {
                (h * aw / ah, h)
            } else {
                (w, w * ah / aw)
            }
        }
        None => (w, h),
    };
    let cx = (x0 + (w - cw) / 2.0).floor();
    let cy = (y0 + (h - ch) / 2.0).floor();
    let rect = Rect {
        x: px(cx),
        y: px(cy),
        width: px(cw.floor()).clamp(1, source.width.max(1)),
        height: px(ch.floor()).clamp(1, source.height.max(1)),
    };
    ImagePlan {
        crop: rect,
        renditions: spec.renditions.clone(),
        encoding: encoding.clone(),
    }
}

impl ImagePlan {
    /// The filter graph: crop once, split, scale each rendition, `[o0]`...
    #[must_use]
    pub fn filter(&self) -> String {
        let c = self.crop;
        let n = self.renditions.len();
        let mut f = format!(
            "[0:v]crop={}:{}:{}:{},setsar=1,format=yuv420p,split={n}",
            c.width, c.height, c.x, c.y
        );
        for i in 0..n {
            let _ = write!(f, "[s{i}]");
        }
        for (i, (_, size)) in self.renditions.iter().enumerate() {
            let _ = write!(
                f,
                ";[s{i}]scale={}:{}:flags=lanczos[o{i}]",
                size.width, size.height
            );
        }
        f
    }

    /// Where each rendition goes under `out_dir`: `<name>.webp`.
    #[must_use]
    pub fn outputs(&self, out_dir: &Path) -> Vec<(String, PathBuf)> {
        self.renditions
            .iter()
            .map(|(name, _)| (name.clone(), out_dir.join(format!("{name}.webp"))))
            .collect()
    }

    /// ffmpeg arguments: one decoded frame, every rendition as WebP. No
    /// metadata, no EXIF or XMP, bit-exact.
    #[must_use]
    pub fn args(&self, input: &Path, out_dir: &Path) -> Vec<OsString> {
        let mut a: Vec<OsString> =
            os(&["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]).collect();
        if let Some(t) = self.encoding.threads {
            a.extend(os(&["-threads", &t.to_string()]));
        }
        a.push("-i".into());
        a.push(input.as_os_str().to_owned());
        a.extend(os(&["-filter_complex", &self.filter()]));
        for (i, (_, path)) in self.outputs(out_dir).into_iter().enumerate() {
            a.extend(os(&[
                "-map",
                &format!("[o{i}]"),
                "-frames:v",
                "1",
                "-c:v",
                "libwebp",
                "-quality",
                "82",
                "-map_metadata",
                "-1",
                "-fflags",
                "+bitexact",
                "-flags:v",
                "+bitexact",
                "-f",
                "webp",
            ]));
            a.push(path.into_os_string());
        }
        a
    }
}
