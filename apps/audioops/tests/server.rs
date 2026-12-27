//! The server over stdio, with stand-ins for `pw-dump` and `pw-record`: no sound server needed.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use std::{f32::consts::TAU, fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

use mbr_mcp_testkit::{StdioClient, assert_tools_match_snapshot};
use serde_json::{Value, json};
use tempfile::TempDir;

const RATE: usize = 48_000;

fn sweep(from: f32, seconds: usize) -> Vec<f32> {
    let mut at = 0.0f32;
    (0..RATE * seconds)
        .map(|i| {
            // Up an octave every 3 seconds, then again, so no two places are alike for long.
            let t = i as f32 / RATE as f32;
            at = (at + from * (t * 0.37).sin().exp2() / RATE as f32).fract();
            0.4 * (TAU * at).sin()
        })
        .collect()
}

fn tone(hz: f32) -> Vec<f32> {
    (0..RATE * 5)
        .map(|i| 0.4 * (TAU * (hz * i as f32 / RATE as f32).fract()).sin())
        .collect()
}

fn bytes(mono: &[f32]) -> Vec<u8> {
    mono.iter().flat_map(|s| s.to_le_bytes()).collect()
}

fn wav(path: &Path, mono: &[f32]) {
    let data: Vec<u8> = mono
        .iter()
        .flat_map(|s| ((s * 32_767.0) as i16).to_le_bytes())
        .collect();
    let mut out = b"RIFF".to_vec();
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend((RATE as u32).to_le_bytes());
    out.extend((RATE as u32 * 2).to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    fs::write(path, out).unwrap();
}

/// Streams that play what is in the files named after them.
struct Desk(TempDir);

impl Desk {
    fn new() -> Self {
        let desk = Self(tempfile::tempdir().unwrap());
        let volume = |muted: bool| json!({ "volume": 1.0, "mute": muted, "channelVolumes": [1.0] });
        let node = |id: u64, app: &str, state: &str, muted: bool| {
            json!({
                "id": id, "type": "PipeWire:Interface:Node",
                "info": {
                    "state": state,
                    "props": {
                        "media.class": "Stream/Output/Audio", "object.serial": id, "client.id": id + 100,
                        "application.name": app, "node.driver-id": 1,
                    },
                    "params": { "Props": [volume(muted)] }
                }
            })
        };
        let client = |id: u64, pid: u64| {
            json!({ "id": id + 100, "type": "PipeWire:Interface:Client",
                    "info": { "props": { "pipewire.sec.pid": pid } } })
        };
        let device = json!({
            "id": 1, "type": "PipeWire:Interface:Node",
            "info": {
                "state": "running",
                "props": { "media.class": "Audio/Sink", "object.serial": 1, "node.description": "Speakers" },
                "params": { "Props": [volume(true)] }
            }
        });
        // Numbers no real process can have, so no parent is found for them.
        let base = 1 << 30;
        let dump = json!([
            device,
            client(41, base + 1),
            node(41, "Player", "running", false),
            client(42, base + 2),
            node(42, "Quiet", "running", false),
            client(43, base + 3),
            node(43, "Muted", "running", true),
            client(44, base + 4),
            node(44, "Paused", "suspended", false),
            client(45, base + 5),
            node(45, "Discord", "running", false),
        ]);
        fs::write(desk.path("dump.json"), dump.to_string()).unwrap();
        desk.script("pw-dump", "cat \"$HERE/dump.json\"");
        // Plays the target's file, as much of it as was asked for.
        desk.script(
            "pw-record",
            "while [ $# -gt 0 ]; do\n\
             case $1 in --target) id=$2;; --sample-count) n=$2;; esac; shift\n\
             done\n\
             echo \"$id\" >> \"$HERE/asked\"\n\
             head -c $((n * 4)) \"$HERE/$id.raw\"",
        );
        desk.sound(42, &vec![0.0; RATE * 5]);
        desk.sound(45, &tone(440.0));
        desk
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.0.path().join(name)
    }

    fn script(&self, name: &str, body: &str) {
        let here = self.0.path().display();
        let path = self.path(name);
        fs::write(
            &path,
            format!("#!/usr/bin/env bash\nHERE='{here}'\n{body}\n"),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn sound(&self, stream: u64, mono: &[f32]) {
        fs::write(self.path(&format!("{stream}.raw")), bytes(mono)).unwrap();
    }

    fn server(&self, args: &[&str]) -> StdioClient {
        let path = format!(
            "{}:{}",
            self.0.path().display(),
            std::env::var("PATH").unwrap()
        );
        let mut command = Command::new(env!("CARGO_BIN_EXE_audioops"));
        command.args(args).env("PATH", path);
        command.env_remove("AUDIOOPS_MCP_ALLOW_APPS");
        StdioClient::spawn_command(command).unwrap()
    }
}

/// The sentence, the numbers, and whether it was an error.
fn call(client: &StdioClient, tool: &str, args: Value) -> (String, Value, bool) {
    let result = client.call(tool, args).unwrap();
    let wire = serde_json::to_value(&result).unwrap();
    (
        wire["content"][0]["text"].as_str().unwrap().to_owned(),
        wire["structuredContent"].clone(),
        result.is_error == Some(true),
    )
}

#[test]
fn the_tools_are_as_agreed() {
    let desk = Desk::new();
    let client = desk.server(&[]);
    let snapshot = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tools.json");
    assert_tools_match_snapshot(&client, snapshot);
    for tool in client.tools().unwrap() {
        let hints = tool.annotations.unwrap();
        assert_eq!(hints.read_only_hint, Some(true), "{}", tool.name);
    }
}

#[test]
fn a_tone_is_described() {
    let desk = Desk::new();
    desk.sound(41, &tone(440.0));
    let client = desk.server(&[]);
    let pid = (1 << 30) + 1;
    for source in [
        json!({ "app": "player" }),
        json!({ "stream": 41 }),
        json!({ "pid": pid }),
    ] {
        let mut args = source;
        args["seconds"] = 1.into();
        let (text, numbers, failed) = call(&client, "listen", args);
        assert!(!failed, "{text}");
        assert!(
            text.contains("a steady 440 Hz tone in 1 s of Player"),
            "{text}"
        );
        assert!(
            text.contains("Speakers is muted, so nobody hears it"),
            "{text}"
        );
        assert_eq!(numbers["sound"]["silent"], false);
        assert_eq!(numbers["stream"]["pid"], pid);
    }
}

#[test]
fn a_picture_comes_when_asked_for() {
    let desk = Desk::new();
    desk.sound(41, &tone(440.0));
    let client = desk.server(&[]);
    let args = json!({ "app": "Player", "seconds": 2, "spectrogram": true });
    let wire = serde_json::to_value(client.call("listen", args).unwrap()).unwrap();
    assert_eq!(wire["content"][1]["mimeType"], "image/png");
    assert!(
        wire["content"][1]["data"]
            .as_str()
            .unwrap()
            .starts_with("iVBOR")
    );
    let args = json!({ "app": "Quiet", "seconds": 1, "spectrogram": true });
    let wire = serde_json::to_value(client.call("listen", args).unwrap()).unwrap();
    assert_eq!(wire["content"].as_array().unwrap().len(), 1);
}

#[test]
fn each_kind_of_nothing_has_its_own_answer() {
    let desk = Desk::new();
    let client = desk.server(&[]);
    let (text, numbers, failed) = call(&client, "listen", json!({ "app": "Quiet", "seconds": 1 }));
    assert!(!failed && text.contains("only silence"), "{text}");
    assert_eq!(numbers["sound"]["silent"], true);
    for (args, want) in [
        (json!({ "pid": 5 }), "has no sound output"),
        (
            json!({ "app": "Paused" }),
            "is not playing: its stream is suspended",
        ),
        (json!({ "app": "Muted" }), "is muted"),
        (json!({ "app": "Discord" }), "may be carrying a call"),
        (json!({ "stream": 45 }), "may be carrying a call"),
        (json!({}), "exactly one of"),
        (json!({ "app": "Quiet", "stream": 42 }), "exactly one of"),
        (
            json!({ "app": "Quiet", "seconds": 31 }),
            "at most 30 seconds",
        ),
        (
            json!({ "app": "Quiet", "seconds": -1 }),
            "at most 30 seconds",
        ),
    ] {
        let (text, _, failed) = call(&client, "listen", args.clone());
        assert!(failed && text.contains(want), "{args}: {text}");
    }
    // Only the quiet one was ever recorded.
    assert_eq!(fs::read_to_string(desk.path("asked")).unwrap(), "42\n");
}

#[test]
fn only_the_person_starting_it_allows_a_call_app() {
    let desk = Desk::new();
    let args = json!({ "app": "Discord", "seconds": 1, "allow_apps": ["Discord"] });
    let (_, _, failed) = call(&desk.server(&[]), "listen", args.clone());
    assert!(failed);
    let client = desk.server(&["--allow-app", "discord"]);
    let (text, _, failed) = call(&client, "listen", args);
    assert!(!failed && text.contains("440 Hz"), "{text}");
}

#[test]
fn streams_are_listed_without_recording() {
    let desk = Desk::new();
    let (text, numbers, _) = call(&desk.server(&[]), "list_streams", json!({}));
    assert_eq!(numbers["streams"].as_array().unwrap().len(), 5);
    assert!(
        text.contains("stream 41: Player, pid 1073741825, playing"),
        "{text}"
    );
    assert!(
        text.contains("Discord") && text.contains("private: may carry a call"),
        "{text}"
    );
    assert_eq!(numbers["streams"][4]["allowed"], false);
    assert!(!desk.path("asked").exists());
}

#[test]
fn files_are_compared_and_described() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let desk = Desk::new();
    let song = sweep(500.0, 20);
    wav(&desk.path("song.wav"), &song);
    wav(&desk.path("other.wav"), &sweep(630.0, 20));
    let quieter: Vec<f32> = song[RATE * 7..].iter().map(|s| s * 0.1).collect();
    desk.sound(41, &quieter);
    let client = desk.server(&[]);
    let against = |app: &str, name: &str| {
        let args = json!({ "app": app, "seconds": 4, "reference": desk.path(name) });
        call(&client, "compare", args)
    };
    let (text, numbers, failed) = against("Player", "song.wav");
    assert!(
        !failed && text.contains("is playing this file, from 7"),
        "{text}"
    );
    assert_eq!(numbers["verdict"], "same");
    let (text, numbers, _) = against("Player", "other.wav");
    assert_eq!(numbers["verdict"], "different", "{text}");
    let (text, numbers, failed) = against("Quiet", "song.wav");
    assert!(!failed && numbers["silent"] == true, "{text}");
    let (text, _, failed) = against("Player", "missing.wav");
    assert!(failed && text.contains("could not be opened"), "{text}");
    fs::write(desk.path("notes.txt"), "not sound").unwrap();
    let (text, _, failed) = against("Player", "notes.txt");
    assert!(
        failed && text.contains("could not be read as sound"),
        "{text}"
    );

    let args = json!({ "path": desk.path("song.wav") });
    let (text, numbers, failed) = call(&client, "analyse_file", args);
    assert!(!failed && text.contains("The file has sound"), "{text}");
    assert_eq!(numbers["sound"]["seconds"], 20.0);
}
