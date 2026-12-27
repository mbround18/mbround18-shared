//! Running ffprobe and ffmpeg.
//!
//! Every process:
//! - is spawned directly from an argument vector, never through a shell;
//! - has stdin closed and is killed if its future is dropped;
//! - has stdout and stderr drained at the same time into bounded buffers, so
//!   a chatty decoder can't fill memory or block on a full pipe;
//! - has a hard timeout (10 minutes for ffmpeg, 1 minute for ffprobe by
//!   default) and is killed past it, giving [`FailureCode::Timeout`];
//! - when it reports `-progress`, is killed once `out_time` stops moving for
//!   the stall limit (60 seconds by default), also [`FailureCode::Timeout`];
//! - gives [`FailureCode::ToolUnavailable`] when the binary can't be started;
//! - runs inside a `tracing` span `ffmpeg.run` with `operation`, `program`,
//!   `outcome` and `duration_ms`.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use serde::Deserialize;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader},
    process::Command,
    time::Instant,
};
use tracing::Instrument as _;

use crate::{
    location,
    plan::{
        ImagePlan, JoinPlan, LadderPlan, MixPlan, POSTER_MIN_YAVG, PosterPlan, Rung,
        SOUND_CONTAINERS, Size, Soundtrack,
    },
    probe::{self, Media, Source},
    types::{Failure, FailureCode},
};

/// The most of stderr kept for a failure's detail and for counting warnings.
const STDERR_KEEP: usize = 64 * 1024;
/// The most of stdout kept when it is the answer (ffprobe's JSON).
const STDOUT_KEEP: usize = 4 * 1024 * 1024;
/// The share of the probed duration every output must reach.
pub const MIN_OUTPUT_PERCENT: u64 = 97;

/// How long each kind of run may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// Longest an ffmpeg run may take.
    pub ffmpeg: Duration,
    /// Longest ffprobe may take.
    pub ffprobe: Duration,
    /// Longest ffmpeg's `out_time` may stand still.
    pub stall: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            ffmpeg: Duration::from_mins(10),
            ffprobe: Duration::from_secs(60),
            stall: Duration::from_secs(60),
        }
    }
}

/// Where ffmpeg and ffprobe are, and how long they may take.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    /// The ffmpeg binary: a path, or a name looked up on `PATH`.
    pub ffmpeg: PathBuf,
    /// The ffprobe binary: a path, or a name looked up on `PATH`.
    pub ffprobe: PathBuf,
    /// Time limits.
    pub timeouts: Timeouts,
}

impl Default for Ffmpeg {
    /// `ffmpeg` and `ffprobe` from `PATH`.
    fn default() -> Self {
        Self {
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
            timeouts: Timeouts::default(),
        }
    }
}

/// The ladder's outputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ladder {
    /// Each rung and the file written for it, largest first.
    pub outputs: Vec<(Rung, PathBuf)>,
    /// e.g. `decode_errors: 131`, for a corrupt-but-complete input.
    pub warnings: Vec<String>,
}

/// The poster written.
#[derive(Debug, Clone, PartialEq)]
pub struct Poster {
    /// `<out_dir>/poster.jpg`.
    pub path: PathBuf,
    /// Its size.
    pub size: Size,
    /// Where in the clip it was taken.
    pub seek_ms: u32,
    /// Average luma of the chosen frame, when ffmpeg reported it.
    pub yavg: Option<f64>,
}

/// An image's renditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// Rendition name (`512`, `1500x500`...) and the file written.
    pub outputs: Vec<(String, PathBuf)>,
}

/// What an output measures as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    /// The file measured.
    pub path: PathBuf,
    /// The container's duration; 0 when unknown.
    pub duration_ms: u32,
    /// The first video stream's width; 0 without one.
    pub width: u32,
    /// The first video stream's height; 0 without one.
    pub height: u32,
    /// File size.
    pub bytes: u64,
    /// The container's bitrate, when known.
    pub bitrate_kbps: Option<u32>,
}

/// How a process ended.
#[derive(Debug)]
struct Finished {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Tail,
}

/// The first [`STDERR_KEEP`] bytes of a stream, and how many lines it had.
#[derive(Debug, Default)]
struct Tail {
    kept: Vec<u8>,
    lines: usize,
}

impl Tail {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.kept).into_owned()
    }

    /// Lines that aren't the poster's own `lavfi.signalstats` report.
    fn error_lines(&self) -> usize {
        let reports = self
            .text()
            .lines()
            .filter(|l| l.starts_with("frame:") || l.starts_with("lavfi."))
            .count();
        self.lines.saturating_sub(reports)
    }

    fn summary(&self) -> String {
        let text = self.text();
        let mut s: String = text.trim().lines().take(5).collect::<Vec<_>>().join(" | ");
        s.truncate(400);
        s
    }
}

async fn drain<R: AsyncRead + Unpin>(mut r: R, keep: usize) -> Tail {
    let mut tail = Tail::default();
    let mut buf = [0u8; 8192];
    loop {
        match r.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                #[allow(
                    clippy::naive_bytecount,
                    reason = "8 KiB chunks; not worth a dependency"
                )]
                let newlines = buf[..n].iter().filter(|b| **b == b'\n').count();
                tail.lines += newlines;
                let room = keep.saturating_sub(tail.kept.len());
                tail.kept.extend_from_slice(&buf[..n.min(room)]);
            }
        }
    }
    tail
}

/// Count `out_time` changes in `-progress` output.
async fn watch_progress<R: AsyncRead + Unpin>(r: R, ticks: Arc<AtomicU64>) {
    let mut lines = BufReader::new(r).lines();
    let mut last = String::new();
    while let Ok(Some(line)) = lines.next_line().await {
        if let Some(t) = line.strip_prefix("out_time_us=")
            && t != last
        {
            t.clone_into(&mut last);
            ticks.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[derive(Clone, Copy)]
enum Stdout {
    Capture,
    /// Raw samples, up to this many bytes.
    Samples(usize),
    Progress,
}

fn name(program: &Path) -> String {
    program.file_name().map_or_else(
        || program.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// How a run ended, for the span's `outcome`.
fn outcome(result: &Result<Finished, Failure>) -> &'static str {
    match result {
        Ok(done) if done.status.success() => "ok",
        Ok(_) => "exit_nonzero",
        Err(f) => f.code.as_str(),
    }
}

/// Run `program` inside an `ffmpeg.run` span, enforcing `timeout` and, for
/// [`Stdout::Progress`], `stall`.
async fn run(
    operation: &'static str,
    program: &Path,
    args: &[OsString],
    stdout_mode: Stdout,
    timeout: Duration,
    stall: Duration,
) -> Result<Finished, Failure> {
    let span = tracing::info_span!(
        "ffmpeg.run",
        operation,
        program = %name(program),
        outcome = tracing::field::Empty,
        duration_ms = tracing::field::Empty,
    );
    let started = Instant::now();
    let result = run_inner(program, args, stdout_mode, timeout, stall)
        .instrument(span.clone())
        .await;
    span.record("outcome", outcome(&result));
    span.record(
        "duration_ms",
        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    );
    result
}

async fn run_inner(
    program: &Path,
    args: &[OsString],
    stdout_mode: Stdout,
    timeout: Duration,
    stall: Duration,
) -> Result<Finished, Failure> {
    let who = name(program);
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| {
            let code = match e.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                    FailureCode::ToolUnavailable
                }
                _ => FailureCode::ProcessingFailed,
            };
            Failure::new(code, format!("{who} could not start: {e}"))
        })?;

    let (Some(stderr_pipe), Some(stdout_pipe)) = (child.stderr.take(), child.stdout.take()) else {
        return Err(Failure::processing(format!("{who}: pipes were not opened")));
    };
    let stderr = tokio::spawn(drain(stderr_pipe, STDERR_KEEP));
    let ticks = Arc::new(AtomicU64::new(0));
    let stdout = match stdout_mode {
        Stdout::Capture => tokio::spawn(async move { drain(stdout_pipe, STDOUT_KEEP).await.kept }),
        Stdout::Samples(keep) => tokio::spawn(async move { drain(stdout_pipe, keep).await.kept }),
        Stdout::Progress => {
            let ticks = ticks.clone();
            tokio::spawn(async move {
                watch_progress(stdout_pipe, ticks).await;
                Vec::new()
            })
        }
    };

    let started = Instant::now();
    let mut seen = 0;
    let mut moved = started;
    let period = Duration::from_millis(250)
        .min(stall / 4)
        .max(Duration::from_millis(1));
    let mut check = tokio::time::interval(period);
    let killed = loop {
        tokio::select! {
            status = child.wait() => {
                let status = status.map_err(|e| Failure::processing(format!("{who}: {e}")))?;
                break Ok(status);
            }
            _ = check.tick() => {
                let now = Instant::now();
                let t = ticks.load(Ordering::Relaxed);
                if t != seen {
                    seen = t;
                    moved = now;
                }
                if now.duration_since(started) >= timeout {
                    break Err(format!("{who} timed out after {} s", timeout.as_secs_f64()));
                }
                if matches!(stdout_mode, Stdout::Progress) && now.duration_since(moved) >= stall {
                    break Err(format!("{who} made no progress for {} s", stall.as_secs_f64()));
                }
            }
        }
    };
    match killed {
        Ok(status) => Ok(Finished {
            status,
            stdout: stdout.await.unwrap_or_default(),
            stderr: stderr.await.unwrap_or_default(),
        }),
        Err(why) => {
            let _ = child.kill().await;
            stdout.abort();
            stderr.abort();
            tracing::warn!(program = %who, "{why}");
            Err(Failure::new(FailureCode::Timeout, why))
        }
    }
}

#[derive(Deserialize)]
struct OutputProbe {
    #[serde(default)]
    streams: Vec<OutputStream>,
    format: Option<OutputFormat>,
}

#[derive(Deserialize)]
struct OutputStream {
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}

#[derive(Deserialize)]
struct OutputFormat {
    duration: Option<String>,
    size: Option<String>,
    bit_rate: Option<String>,
}

/// Rounded and saturated into `u32`; NaN is 0.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to u32's range first; `as` saturates and maps NaN to 0"
)]
fn to_u32(v: f64) -> u32 {
    v.round().clamp(0.0, f64::from(u32::MAX)) as u32
}

/// `YAVG` from the poster's `metadata=mode=print` lines. The first one is the
/// frame written: `thumbnail` may pass another through before `-frames:v 1`
/// stops the graph.
fn yavg(stderr: &str) -> Option<f64> {
    stderr
        .lines()
        .filter_map(|l| l.strip_prefix("lavfi.signalstats.YAVG="))
        .find_map(|v| v.trim().parse().ok())
}

/// `ffmpeg version 5.1.9-0+deb12u1 Copyright ...` to `5.1.9-0+deb12u1`.
#[must_use]
pub fn parse_version(banner: &str) -> Option<String> {
    let first = banner.lines().next()?;
    let rest = first.strip_prefix("ffmpeg version ")?;
    rest.split_whitespace().next().map(str::to_owned)
}

/// Whether every output reaches [`MIN_OUTPUT_PERCENT`] of `probed_ms`.
/// Nothing is checked when `probed_ms` is 0 (unknown).
///
/// # Errors
///
/// [`FailureCode::Unreadable`] with detail `decode_incomplete` for the first
/// output that falls short: a truncated upload probes at full length and
/// ffmpeg exits 0 on it.
pub fn check_complete(probed_ms: u32, measured: &[Measured]) -> Result<(), Failure> {
    if probed_ms == 0 {
        return Ok(());
    }
    for m in measured {
        if u64::from(m.duration_ms) * 100 < u64::from(probed_ms) * MIN_OUTPUT_PERCENT {
            tracing::warn!(
                output = %m.path.display(),
                output_ms = m.duration_ms,
                probed_ms,
                "output shorter than the probe: decode incomplete"
            );
            return Err(Failure::unreadable("decode_incomplete"));
        }
    }
    Ok(())
}

impl Ffmpeg {
    /// ffmpeg and ffprobe at the given paths (or names looked up on `PATH`).
    pub fn new(
        ffmpeg: impl Into<PathBuf>,
        ffprobe: impl Into<PathBuf>,
        timeouts: Timeouts,
    ) -> Self {
        Self {
            ffmpeg: ffmpeg.into(),
            ffprobe: ffprobe.into(),
            timeouts,
        }
    }

    /// The ffmpeg version string (`6.1.1-3ubuntu5`), for a startup check.
    ///
    /// # Errors
    ///
    /// [`FailureCode::ToolUnavailable`] when ffmpeg can't be started,
    /// [`FailureCode::Timeout`] past the ffprobe limit, and
    /// [`FailureCode::ProcessingFailed`] for an unrecognised banner.
    pub async fn version(&self) -> Result<String, Failure> {
        let done = run(
            "version",
            &self.ffmpeg,
            &[OsString::from("-version")],
            Stdout::Capture,
            self.timeouts.ffprobe,
            self.timeouts.stall,
        )
        .await?;
        let text = String::from_utf8_lossy(&done.stdout);
        parse_version(&text)
            .ok_or_else(|| Failure::processing(format!("unrecognised ffmpeg -version: {text:.80}")))
    }

    /// Probe `path`.
    ///
    /// # Errors
    ///
    /// [`FailureCode::Unreadable`] when ffprobe fails on the file or prints
    /// something that isn't its JSON; [`FailureCode::ToolUnavailable`] and
    /// [`FailureCode::Timeout`] as for any run.
    pub async fn probe(&self, path: &Path) -> Result<Source, Failure> {
        let done = run(
            "probe",
            &self.ffprobe,
            &probe::args(path),
            Stdout::Capture,
            self.timeouts.ffprobe,
            self.timeouts.stall,
        )
        .await
        .map_err(|f| match f.code {
            FailureCode::ToolUnavailable | FailureCode::Timeout => f,
            _ => Failure::new(FailureCode::Unreadable, f.detail),
        })?;
        if !done.status.success() {
            return Err(Failure::unreadable(format!(
                "ffprobe {}: {}",
                done.status,
                done.stderr.summary()
            )));
        }
        probe::parse(&done.stdout)
    }

    /// The point `path` records, if any (see [`crate::location`]). ffprobe
    /// failing on it reads as [`location::Recorded::Malformed`].
    ///
    /// # Errors
    ///
    /// [`FailureCode::ToolUnavailable`] or [`FailureCode::Timeout`] only.
    pub async fn recorded_point(&self, path: &Path) -> Result<location::Recorded, Failure> {
        let done = run(
            "recorded_point",
            &self.ffprobe,
            &location::args(path),
            Stdout::Capture,
            self.timeouts.ffprobe,
            self.timeouts.stall,
        )
        .await?;
        if !done.status.success() {
            return Ok(location::Recorded::Malformed);
        }
        Ok(location::parse(&done.stdout))
    }

    /// Run the ladder into `out_dir`. Decode errors on a run that finishes
    /// are [`Ladder::warnings`].
    ///
    /// # Errors
    ///
    /// [`FailureCode::ProcessingFailed`] on a non-zero exit,
    /// [`FailureCode::Timeout`] past the ffmpeg limit or on a stall, and
    /// [`FailureCode::ToolUnavailable`].
    pub async fn transcode(
        &self,
        plan: &LadderPlan,
        input: &Path,
        out_dir: &Path,
    ) -> Result<Ladder, Failure> {
        let done = run(
            "transcode",
            &self.ffmpeg,
            &plan.args(input, out_dir),
            Stdout::Progress,
            self.timeouts.ffmpeg,
            self.timeouts.stall,
        )
        .await?;
        if !done.status.success() {
            return Err(Failure::processing(format!(
                "ffmpeg {}: {}",
                done.status,
                done.stderr.summary()
            )));
        }
        let mut warnings = Vec::new();
        let errors = done.stderr.error_lines();
        if errors > 0 {
            warnings.push(format!("decode_errors: {errors}"));
        }
        Ok(Ladder {
            outputs: plan
                .rungs
                .iter()
                .map(|r| (r.clone(), out_dir.join(r.file_name())))
                .collect(),
            warnings,
        })
    }

    /// Cut `clips` together, one for each of the plan's cuts, into the MP4 `output`.
    ///
    /// # Errors
    ///
    /// [`FailureCode::ProcessingFailed`] without clips, with more or fewer than the cuts, or on a non-zero exit,
    /// [`FailureCode::Timeout`] past the ffmpeg limit or on a stall, and
    /// [`FailureCode::ToolUnavailable`].
    pub async fn join(
        &self,
        plan: &JoinPlan,
        clips: &[PathBuf],
        output: &Path,
    ) -> Result<(), Failure> {
        if clips.is_empty() || clips.len() != plan.cuts.len() {
            return Err(Failure::processing(
                "no clips to join, or not one for each cut",
            ));
        }
        self.write("join", &plan.args(clips, output)).await
    }

    /// Put `sound` on `film`, as the MP4 `output` (a different file). The picture is copied.
    ///
    /// # Errors
    ///
    /// [`FailureCode::ProcessingFailed`] for an empty soundtrack or on a non-zero exit (a
    /// recording that isn't one, say), [`FailureCode::Timeout`] past the ffmpeg limit or on a
    /// stall, and [`FailureCode::ToolUnavailable`].
    pub async fn mix(
        &self,
        plan: &MixPlan,
        film: &Path,
        sound: &Soundtrack,
        output: &Path,
    ) -> Result<(), Failure> {
        if sound.is_empty() {
            return Err(Failure::processing("no sound to put on the film"));
        }
        self.write("mix", &plan.args(film, sound, output)).await
    }

    async fn write(&self, operation: &'static str, args: &[OsString]) -> Result<(), Failure> {
        let done = run(
            operation,
            &self.ffmpeg,
            args,
            Stdout::Progress,
            self.timeouts.ffmpeg,
            self.timeouts.stall,
        )
        .await?;
        if done.status.success() {
            Ok(())
        } else {
            Err(Failure::processing(format!(
                "ffmpeg {}: {}",
                done.status,
                done.stderr.summary()
            )))
        }
    }

    /// How long a recording is, in milliseconds. Safe on a file someone uploaded: only
    /// [`SOUND_CONTAINERS`] are opened.
    ///
    /// # Errors
    ///
    /// [`FailureCode::Unreadable`] when it isn't a recording or its length can't be told,
    /// [`FailureCode::Timeout`] and [`FailureCode::ToolUnavailable`].
    pub async fn sound_length(&self, path: &Path) -> Result<u32, Failure> {
        let args: Vec<OsString> = [
            OsStr::new("-v"),
            OsStr::new("error"),
            OsStr::new("-format_whitelist"),
            OsStr::new(SOUND_CONTAINERS),
            OsStr::new("-print_format"),
            OsStr::new("json"),
            OsStr::new("-show_entries"),
            OsStr::new("format=duration:stream=codec_type"),
            path.as_os_str(),
        ]
        .iter()
        .map(|s| s.to_os_string())
        .collect();
        let done = run(
            "sound_length",
            &self.ffprobe,
            &args,
            Stdout::Capture,
            self.timeouts.ffprobe,
            self.timeouts.stall,
        )
        .await?;
        let refuse = |why: String| Failure::new(FailureCode::Unreadable, why);
        if !done.status.success() {
            return Err(refuse(done.stderr.summary()));
        }
        let out: OutputProbe =
            serde_json::from_slice(&done.stdout).map_err(|e| refuse(e.to_string()))?;
        if !out
            .streams
            .iter()
            .any(|s| s.codec_type.as_deref() == Some("audio"))
        {
            return Err(refuse("no audio stream".into()));
        }
        out.format
            .and_then(|f| f.duration)
            .and_then(|d| d.parse::<f64>().ok())
            .map(|s| to_u32(s * 1000.0))
            .filter(|&ms| ms > 0)
            .ok_or_else(|| refuse("no length".into()))
    }

    /// The start of a recording as mono samples at `rate`, up to `longest`. Safe on a file
    /// someone uploaded, like [`Self::sound_length`].
    ///
    /// # Errors
    ///
    /// [`FailureCode::Unreadable`] when it isn't a recording ffmpeg can read,
    /// [`FailureCode::Timeout`] and [`FailureCode::ToolUnavailable`].
    pub async fn decode_sound(
        &self,
        path: &Path,
        rate: u32,
        longest: Duration,
    ) -> Result<Vec<f32>, Failure> {
        let mut args: Vec<OsString> = [
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            SOUND_CONTAINERS,
            "-i",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        args.push(path.as_os_str().to_owned());
        args.extend(["-map", "0:a:0", "-ac", "1", "-ar"].map(OsString::from));
        args.push(rate.to_string().into());
        args.push("-t".into());
        args.push(longest.as_secs_f64().to_string().into());
        args.extend(["-f", "f32le", "pipe:1"].map(OsString::from));
        let samples = u128::from(rate) * longest.as_millis() / 1000 + u128::from(rate);
        let keep = usize::try_from(samples * 4).unwrap_or(usize::MAX);
        let done = run(
            "decode_sound",
            &self.ffmpeg,
            &args,
            Stdout::Samples(keep),
            self.timeouts.ffmpeg,
            self.timeouts.stall,
        )
        .await?;
        if !done.status.success() || done.stdout.is_empty() {
            let why = done.stderr.summary();
            let why = if why.is_empty() {
                "no sound in it".into()
            } else {
                why
            };
            return Err(Failure::new(FailureCode::Unreadable, why));
        }
        let (samples, _) = done.stdout.as_chunks::<4>();
        Ok(samples.iter().map(|b| f32::from_le_bytes(*b)).collect())
    }

    /// Write `out_dir/poster.jpg` from the first seek point whose frame
    /// averages at least [`POSTER_MIN_YAVG`], or else the brightest one.
    ///
    /// # Errors
    ///
    /// [`FailureCode::ProcessingFailed`] when no seek point gives a frame,
    /// [`FailureCode::Timeout`] and [`FailureCode::ToolUnavailable`].
    pub async fn poster(
        &self,
        plan: &PosterPlan,
        input: &Path,
        out_dir: &Path,
    ) -> Result<Poster, Failure> {
        let chosen = out_dir.join("poster.jpg");
        let mut best: Option<Poster> = None;
        let mut last_error = String::from("no frame at any seek point");
        for (i, &seek) in plan.seeks_ms.iter().enumerate() {
            let candidate = out_dir.join(format!("poster-{i}.jpg"));
            let done = run(
                "poster",
                &self.ffmpeg,
                &plan.args(seek, input, &candidate),
                Stdout::Capture,
                self.timeouts.ffmpeg,
                self.timeouts.stall,
            )
            .await?;
            let written = tokio::fs::metadata(&candidate)
                .await
                .is_ok_and(|m| m.len() > 0);
            if !done.status.success() || !written {
                last_error = format!("ffmpeg {}: {}", done.status, done.stderr.summary());
                continue;
            }
            let bright = yavg(&done.stderr.text());
            let found = Poster {
                path: candidate,
                size: plan.size,
                seek_ms: seek,
                yavg: bright,
            };
            let enough = bright.is_none_or(|y| y >= POSTER_MIN_YAVG);
            let better = best
                .as_ref()
                .is_none_or(|b| bright.unwrap_or(f64::MAX) > b.yavg.unwrap_or(f64::MAX));
            if better {
                best = Some(found);
            }
            if enough {
                break;
            }
        }
        let mut best = best.ok_or_else(|| Failure::processing(format!("poster: {last_error}")))?;
        tokio::fs::rename(&best.path, &chosen)
            .await
            .map_err(|e| Failure::processing(format!("poster: {e}")))?;
        best.path = chosen;
        Ok(best)
    }

    /// The displayed size of a still (or a video's first stream): what an
    /// image upload is checked and cropped against.
    ///
    /// # Errors
    ///
    /// [`FailureCode::Unreadable`] when there is no picture or it has no
    /// size; otherwise as [`Ffmpeg::probe`].
    pub async fn still_size(&self, path: &Path) -> Result<Size, Failure> {
        let source = self.probe(path).await?;
        let video = source
            .video
            .ok_or_else(|| Failure::unreadable("no picture in the upload"))?;
        if video.width == 0 || video.height == 0 {
            return Err(Failure::unreadable("the picture has no size"));
        }
        Ok(Size::new(video.width, video.height))
    }

    /// Every rendition of `plan`, written into `out_dir` in one run.
    ///
    /// # Errors
    ///
    /// [`FailureCode::ProcessingFailed`] for a plan with no renditions or an
    /// output that wasn't written, [`FailureCode::Unreadable`] when ffmpeg
    /// can't decode the input, [`FailureCode::Timeout`] and
    /// [`FailureCode::ToolUnavailable`].
    pub async fn image(
        &self,
        plan: &ImagePlan,
        input: &Path,
        out_dir: &Path,
    ) -> Result<Image, Failure> {
        if plan.renditions.is_empty() {
            return Err(Failure::processing("image: the spec has no renditions"));
        }
        let done = run(
            "image",
            &self.ffmpeg,
            &plan.args(input, out_dir),
            Stdout::Capture,
            self.timeouts.ffmpeg,
            self.timeouts.stall,
        )
        .await?;
        if !done.status.success() {
            return Err(Failure::unreadable(format!(
                "ffmpeg {}: {}",
                done.status,
                done.stderr.summary()
            )));
        }
        let outputs = plan.outputs(out_dir);
        for (_, path) in &outputs {
            let written = tokio::fs::metadata(path).await.is_ok_and(|m| m.len() > 0);
            if !written {
                return Err(Failure::processing(format!(
                    "image: {} was not written",
                    path.display()
                )));
            }
        }
        Ok(Image { outputs })
    }

    /// Measure one file with ffprobe.
    ///
    /// # Errors
    ///
    /// [`FailureCode::ProcessingFailed`] when ffprobe fails on it or its
    /// answer isn't JSON, [`FailureCode::Timeout`] and
    /// [`FailureCode::ToolUnavailable`].
    pub async fn measure(&self, path: &Path) -> Result<Measured, Failure> {
        let args: Vec<OsString> = [
            OsStr::new("-v"),
            OsStr::new("error"),
            OsStr::new("-print_format"),
            OsStr::new("json"),
            OsStr::new("-show_entries"),
            OsStr::new("format=duration,size,bit_rate:stream=codec_type,width,height"),
            path.as_os_str(),
        ]
        .iter()
        .map(|s| s.to_os_string())
        .collect();
        let done = run(
            "measure",
            &self.ffprobe,
            &args,
            Stdout::Capture,
            self.timeouts.ffprobe,
            self.timeouts.stall,
        )
        .await?;
        if !done.status.success() {
            return Err(Failure::processing(format!(
                "ffprobe on output {}: {}",
                path.display(),
                done.stderr.summary()
            )));
        }
        let out: OutputProbe = serde_json::from_slice(&done.stdout)
            .map_err(|e| Failure::processing(format!("ffprobe on output: {e}")))?;
        let format = out.format.as_ref();
        let secs = |s: Option<&String>| s.and_then(|v| v.parse::<f64>().ok());
        let video = out
            .streams
            .iter()
            .find(|s| s.codec_type.as_deref() == Some("video"));
        let bytes = match format
            .and_then(|f| f.size.as_ref())
            .and_then(|s| s.parse().ok())
        {
            Some(b) => b,
            None => tokio::fs::metadata(path).await.map_or(0, |m| m.len()),
        };
        Ok(Measured {
            path: path.to_owned(),
            duration_ms: secs(format.and_then(|f| f.duration.as_ref()))
                .map_or(0, |s| to_u32(s * 1000.0)),
            width: video.and_then(|v| v.width).unwrap_or(0),
            height: video.and_then(|v| v.height).unwrap_or(0),
            bytes,
            bitrate_kbps: secs(format.and_then(|f| f.bit_rate.as_ref()))
                .map(|b| to_u32(b / 1000.0)),
        })
    }

    /// Measure every output and check each reaches 97% of the probed
    /// duration ([`check_complete`]).
    ///
    /// # Errors
    ///
    /// As [`Ffmpeg::measure`] and [`check_complete`].
    pub async fn verify_outputs(
        &self,
        media: &Media,
        outputs: &[PathBuf],
    ) -> Result<Vec<Measured>, Failure> {
        let mut measured = Vec::with_capacity(outputs.len());
        for path in outputs {
            measured.push(self.measure(path).await?);
        }
        check_complete(media.duration_ms, &measured)?;
        Ok(measured)
    }
}

// The watchdog and buffers are private, so they are tested here; everything
// public is tested from `tests/`. `sh` stands in for ffmpeg: the crate itself
// never runs a shell.
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Vec<OsString> {
        vec!["-c".into(), script.into()]
    }

    const LONG: Duration = Duration::from_secs(30);

    #[tokio::test]
    async fn stderr_is_bounded_and_lines_are_counted() {
        let done = run(
            "test",
            Path::new("sh"),
            &sh("i=0; while [ $i -lt 20000 ]; do echo 'error while decoding MB 1 2' >&2; i=$((i+1)); done; echo out"),
            Stdout::Capture,
            LONG,
            LONG,
        )
        .await
        .unwrap();
        assert!(done.status.success());
        assert_eq!(done.stderr.lines, 20_000);
        assert_eq!(done.stderr.kept.len(), STDERR_KEEP);
        assert_eq!(done.stdout, b"out\n");
    }

    #[tokio::test]
    async fn stdout_is_bounded_while_stderr_drains() {
        // Both pipes filled at once: neither blocks the other.
        let done = run(
            "test",
            Path::new("sh"),
            &sh("head -c 6000000 /dev/zero & head -c 200000 /dev/zero >&2; wait"),
            Stdout::Capture,
            LONG,
            LONG,
        )
        .await
        .unwrap();
        assert!(done.status.success());
        assert_eq!(done.stdout.len(), STDOUT_KEEP);
        assert_eq!(done.stderr.kept.len(), STDERR_KEEP);
    }

    #[tokio::test]
    async fn a_run_past_its_timeout_is_killed() {
        let started = std::time::Instant::now();
        let f = run(
            "test",
            Path::new("sh"),
            &sh("sleep 20"),
            Stdout::Capture,
            Duration::from_millis(300),
            LONG,
        )
        .await
        .unwrap_err();
        assert_eq!(f.code, FailureCode::Timeout);
        assert!(f.detail.contains("timed out"), "{f}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn a_stalled_progress_is_killed_and_a_moving_one_is_not() {
        let stalled = run(
            "test",
            Path::new("sh"),
            &sh("echo out_time_us=1; echo out_time_us=2; sleep 20"),
            Stdout::Progress,
            LONG,
            Duration::from_millis(400),
        )
        .await
        .unwrap_err();
        assert_eq!(stalled.code, FailureCode::Timeout);
        assert!(stalled.detail.contains("no progress"), "{stalled}");

        let moving = run(
            "test",
            Path::new("sh"),
            &sh("i=0; while [ $i -lt 12 ]; do echo out_time_us=$i; echo progress=continue; sleep 0.1; i=$((i+1)); done"),
            Stdout::Progress,
            LONG,
            Duration::from_millis(400),
        )
        .await
        .unwrap();
        assert!(moving.status.success());
    }

    #[tokio::test]
    async fn repeating_the_same_out_time_is_a_stall() {
        let f = run(
            "test",
            Path::new("sh"),
            &sh("while true; do echo out_time_us=5; echo progress=continue; sleep 0.05; done"),
            Stdout::Progress,
            LONG,
            Duration::from_millis(400),
        )
        .await
        .unwrap_err();
        assert_eq!(f.code, FailureCode::Timeout);
        assert!(f.detail.contains("no progress"));
    }

    #[tokio::test]
    async fn dropping_the_future_kills_the_process() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("still-running");
        let script = format!("sleep 1; touch {}", marker.display());
        let args = sh(&script);
        let fut = run("test", Path::new("sh"), &args, Stdout::Capture, LONG, LONG);
        let _ = tokio::time::timeout(Duration::from_millis(200), fut).await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert!(!marker.exists(), "the process outlived its future");
    }

    #[test]
    fn brightness_and_error_lines_are_read() {
        assert_eq!(
            yavg(
                "frame:0    pts:0       pts_time:0\nlavfi.signalstats.YAVG=17.25\n\
                  frame:1    pts:18944   pts_time:1.23333\nlavfi.signalstats.YAVG=121.167\n"
            ),
            Some(17.25)
        );
        let tail = Tail {
            kept: b"frame:0 pts:0\nlavfi.signalstats.YAVG=80\n[h264 @ 0x1] error\n".to_vec(),
            lines: 3,
        };
        assert_eq!(tail.error_lines(), 1);
    }
}
