use std::{collections::HashMap, process::Stdio, time::Duration};

use serde_json::Value;
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

use crate::{AudioTap, Device, Error, Permit, Recording, Result, Samples, State, Stream};

const RATE: u32 = 48_000;
/// How long the tools may take beyond the listening itself.
const GRACE: Duration = Duration::from_secs(3);
/// Without these, `PipeWire` connects a recorder whose target is gone to the default source,
/// which is the microphone.
const STAY_ON_TARGET: &str =
    r#"{ "node.dont-fallback": true, "node.dont-reconnect": true, "node.dont-move": true }"#;

/// Lists and records streams through `PipeWire`'s own tools, `pw-dump` and `pw-record`.
///
/// Recording is a side connection: it changes neither what the person hears nor where, and
/// any number of recorders can listen at once, to the same stream or to different ones.
#[derive(Debug, Clone, Copy, Default)]
pub struct PipeWire;

fn text<'a>(props: &'a Value, key: &str) -> Option<&'a str> {
    props[key].as_str().filter(|s| !s.trim().is_empty())
}

/// Numbers arrive as numbers or as text, depending on who set them.
fn number(props: &Value, key: &str) -> Option<u64> {
    let v = &props[key];
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn pid(props: &Value, key: &str) -> Option<u32> {
    number(props, key).and_then(|n| u32::try_from(n).ok())
}

/// Volume in percent as mixers show it (the cube root of the gain), and whether it is muted.
fn level(info: &Value) -> (u32, bool) {
    let props = info["params"]["Props"]
        .as_array()
        .and_then(|all| all.iter().find(|p| p.get("volume").is_some()))
        .unwrap_or(&Value::Null);
    let loudest = props["channelVolumes"]
        .as_array()
        .and_then(|v| v.iter().filter_map(Value::as_f64).reduce(f64::max))
        .unwrap_or(1.0);
    let gain = loudest * props["volume"].as_f64().unwrap_or(1.0);
    let muted = ["mute", "softMute"].iter().any(|k| props[*k] == true);
    ((gain.max(0.0).cbrt() * 100.0).round() as u32, muted)
}

/// Who a stream or client belongs to.
#[derive(Default)]
struct Owner {
    app: Option<String>,
    binary: Option<String>,
    sandbox: Option<String>,
    pid: Option<u32>,
}

impl Owner {
    /// From a stream's own properties and its client's. Programs fill in one or the other.
    fn new(node: &Value, client: &Value) -> Self {
        let either = |key: &str| text(node, key).or_else(|| text(client, key));
        let sandbox = either("pipewire.access.portal.app_id").map(str::to_owned);
        let pulse = either("client.api") == Some("pipewire-pulse");
        // A client's `sec.pid` comes from the kernel. For Pulse clients it is the Pulse
        // server's own, so the number the program gave is used, unless that comes from inside
        // a sandbox, where it can be the number of an unrelated process outside.
        let claimed = || {
            pid(node, "application.process.id").or_else(|| pid(client, "application.process.id"))
        };
        let sandboxed = sandbox.is_some() || either("pipewire.client.access") == Some("flatpak");
        let pid = match (pulse, sandboxed) {
            (true, true) => None,
            (true, false) => claimed(),
            (false, _) => {
                pid(client, "pipewire.sec.pid").or_else(|| if sandboxed { None } else { claimed() })
            }
        };
        Self {
            app: either("application.name")
                .or_else(|| either("node.name"))
                .map(str::to_owned),
            binary: either("application.process.binary").map(str::to_owned),
            sandbox,
            pid,
        }
    }

    fn same(&self, other: &Self) -> bool {
        let both = |a: &Option<String>, b: &Option<String>| a.is_some() && a == b;
        (self.pid.is_some() && self.pid == other.pid)
            || both(&self.sandbox, &other.sandbox)
            || both(&self.binary, &other.binary)
            || both(&self.app, &other.app)
    }
}

/// The output streams in `pw-dump`'s JSON.
///
/// # Errors
///
/// [`Error::Backend`] when it isn't `pw-dump` output.
pub fn parse_streams(json: &[u8]) -> Result<Vec<Stream>> {
    let objects: Vec<Value> = serde_json::from_slice(json)
        .map_err(|e| Error::Backend(format!("pw-dump gave something unexpected: {e}")))?;
    let class = |o: &Value| {
        o["info"]["props"]["media.class"]
            .as_str()
            .map(str::to_owned)
    };
    let mut clients = HashMap::new();
    let mut devices = HashMap::new();
    for o in &objects {
        let Some(id) = o["id"].as_u64() else { continue };
        let info = &o["info"];
        if o["type"].as_str().is_some_and(|t| t.ends_with(":Client")) {
            clients.insert(id, &info["props"]);
        } else if class(o).as_deref() == Some("Audio/Sink") {
            let props = &info["props"];
            let (volume, muted) = level(info);
            let name = text(props, "node.description").or_else(|| text(props, "node.name"));
            devices.insert(
                id,
                Device {
                    name: name.unwrap_or("unknown").to_owned(),
                    volume,
                    muted,
                },
            );
        }
    }
    let owner = |o: &Value| {
        let props = &o["info"]["props"];
        let client = number(props, "client.id").and_then(|id| clients.get(&id).copied());
        Owner::new(props, client.unwrap_or(&Value::Null))
    };
    let listeners: Vec<Owner> = objects
        .iter()
        .filter(|o| class(o).as_deref() == Some("Stream/Input/Audio"))
        .map(owner)
        .collect();
    Ok(objects
        .iter()
        .filter(|o| class(o).as_deref() == Some("Stream/Output/Audio"))
        .filter_map(|o| {
            let info = &o["info"];
            let props = &info["props"];
            let owner = owner(o);
            let (volume, muted) = level(info);
            Some(Stream {
                id: number(props, "object.serial")?,
                uses_input: listeners.iter().any(|l| l.same(&owner)),
                pid: owner.pid,
                app: owner.app.unwrap_or_else(|| "unknown".into()),
                binary: owner.binary,
                sandbox: owner.sandbox,
                title: text(props, "media.name").map(str::to_owned),
                state: match info["state"].as_str() {
                    Some("running") => State::Running,
                    Some("suspended") => State::Suspended,
                    Some("error") => State::Error,
                    _ => State::Idle,
                },
                volume,
                muted,
                device: number(props, "node.driver-id").and_then(|id| devices.get(&id).cloned()),
            })
        })
        .collect())
}

fn start(tool: &str, command: &mut Command) -> Result<tokio::process::Child> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| {
            Error::Backend(format!(
                "{tool} could not start, is PipeWire installed? {e}"
            ))
        })
}

impl AudioTap for PipeWire {
    async fn streams(&self) -> Result<Vec<Stream>> {
        let child = start("pw-dump", &mut Command::new("pw-dump"))?;
        let done = timeout(GRACE, child.wait_with_output())
            .await
            .map_err(|_| Error::Backend("pw-dump took too long".into()))?
            .map_err(|e| Error::Backend(e.to_string()))?;
        if !done.status.success() {
            return Err(Error::Backend(
                "pw-dump failed; is PipeWire running?".into(),
            ));
        }
        parse_streams(&done.stdout)
    }

    async fn record(&self, permit: &Permit, length: Duration) -> Result<Recording> {
        let count = (length.as_secs_f64() * f64::from(RATE)).ceil() as usize;
        let mut command = Command::new("pw-record");
        command
            .args(["--raw", "--format", "f32", "--channels", "1", "--rate"])
            .arg(RATE.to_string())
            .args(["-P", STAY_ON_TARGET, "--target"])
            .arg(permit.stream().id.to_string())
            .arg("--sample-count")
            .arg(count.to_string())
            .arg("-");
        let mut child = start("pw-record", &mut command)?;
        let Some(stdout) = child.stdout.take() else {
            return Err(Error::Backend("pw-record gave no output".into()));
        };
        let mut bytes = Vec::with_capacity(count * 4);
        // A paused stream sends nothing at all, so the wait has an end of its own.
        let read = timeout(
            length + GRACE,
            stdout.take(count as u64 * 4).read_to_end(&mut bytes),
        )
        .await;
        let _ = child.kill().await;
        if let Ok(Err(e)) = read {
            return Err(Error::Backend(e.to_string()));
        }
        tracing::debug!(stream = permit.stream().id, bytes = bytes.len(), "recorded");
        let samples = Samples::from_f32le(RATE, &bytes);
        Ok(Recording {
            ended_early: samples.mono().len() < count,
            samples,
        })
    }

    fn parent_of(&self, pid: u32) -> Option<u32> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The program's name is in brackets and may hold anything; the fields start after it.
        let (_, fields) = stat.rsplit_once(')')?;
        fields
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
            .filter(|p| *p > 0)
    }
}
