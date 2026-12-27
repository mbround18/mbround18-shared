//! The real `PipeWire`, playing into a device that goes nowhere: nothing is heard in the room.
//! Skips when it is missing.
#![cfg(feature = "integration")]
#![allow(
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

mod common;

use std::{
    fs,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

use common::{RATE, sound, tone, tune};
use mbr_audiotap::{
    AudioTap, Error, PipeWire, Policy, State, Stream, Target, Verdict, analyse, compare, listen,
};

/// Stops the program at the end of the test, passed or failed.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A device that goes nowhere, gone when dropped. None without `PipeWire`.
async fn nowhere(name: &str) -> Option<Running> {
    PipeWire.streams().await.ok()?;
    let mut child = Command::new("pw-cli")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let make = format!(
        "create-node adapter {{ factory.name=support.null-audio-sink node.name={name} \
         media.class=Audio/Sink object.linger=false audio.position=[ FL FR ] \
         priority.session=1 priority.driver=1 }}\n"
    );
    std::io::Write::write_all(child.stdin.as_mut()?, make.as_bytes()).ok()?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    Some(Running(child))
}

fn wav(path: &Path, mono: &[f32]) {
    let bytes = (mono.len() * 4) as u32;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x03\0\x01\0");
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 4).to_le_bytes());
    out.extend(b"\x04\0\x20\0data");
    out.extend(bytes.to_le_bytes());
    out.extend(mono.iter().flat_map(|s| s.to_le_bytes()));
    fs::write(path, out).unwrap();
}

/// Play a file into `device` from a child of a shell, as an app's helper process would.
fn play(device: &str, file: &Path) -> Running {
    let child = Command::new("sh")
        .args([
            "-c",
            "pw-play --target \"$0\" \"$1\" & trap 'kill $!' TERM EXIT; wait",
        ])
        .args([device.as_ref(), file.as_os_str()])
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Running(child)
}

impl Running {
    /// Its stream, once it plays.
    async fn stream(&self) -> Stream {
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let streams = PipeWire.streams().await.unwrap();
            let mine = |s: &&Stream| {
                s.state == State::Running
                    && std::iter::successors(s.pid, |p| PipeWire.parent_of(*p))
                        .any(|p| p == self.0.id())
            };
            if let Some(stream) = streams.iter().find(mine) {
                return stream.clone();
            }
        }
        panic!("the player never started");
    }

    /// Ask it to stop, so the shell stops its player too.
    fn stop(&self) {
        let _ = Command::new("kill").arg(self.0.id().to_string()).status();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn hears_one_program_among_several() {
    let Some(_device) = nowhere("mbr-audiotap-test").await else {
        eprintln!("skipped: no PipeWire");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (low, song) = (dir.path().join("low.wav"), dir.path().join("song.wav"));
    wav(&low, &tone(440.0, 0.3, 30.0));
    let music = tune(11, 30.0);
    wav(&song, &music);
    let a = play("mbr-audiotap-test", &low);
    let b = play("mbr-audiotap-test", &song);
    let (a_stream, b_stream) = (a.stream().await, b.stream().await);
    assert_eq!(a_stream.device.unwrap().name, "mbr-audiotap-test");

    let policy = Policy::default();
    let (to_a, to_b) = (Target::Pid(a.0.id()), Target::Pid(b.0.id()));
    let two = Duration::from_secs(2);
    // Three at once, two of them on the same program.
    let (one, again, other) = tokio::join!(
        listen(&PipeWire, &policy, &to_a, two),
        listen(&PipeWire, &policy, &to_a, two),
        listen(&PipeWire, &policy, &to_b, two),
    );
    for heard in [one.unwrap(), again.unwrap()] {
        let found = analyse(&heard.samples);
        assert!(
            (found.pitches.last().unwrap().hz - 440.0).abs() < 2.0,
            "{found:?}"
        );
        assert!(found.pitches.last().unwrap().share > 95.0, "{found:?}");
    }
    let heard = other.unwrap().samples;
    let same = compare(&heard, &sound(music)).unwrap();
    assert_eq!(same.verdict, Verdict::Same, "{same:?}");
    // Made from the same few notes, so it may be unsure, but never the same.
    let other = compare(&heard, &sound(tune(12, 30.0))).unwrap();
    assert_ne!(other.verdict, Verdict::Same, "{other:?}");

    // When a program quits, listening ends; it doesn't move on to another source.
    let (heard, ()) = tokio::join!(
        listen(&PipeWire, &policy, &to_b, Duration::from_secs(8)),
        async {
            tokio::time::sleep(two).await;
            b.stop();
        }
    );
    let heard = heard.unwrap();
    assert!(heard.ended_early && heard.samples.length() < Duration::from_secs(4));

    let gone = Target::Stream(b_stream.id);
    let said = listen(&PipeWire, &policy, &gone, two).await;
    assert!(matches!(said, Err(Error::NotFound(_))), "{said:?}");
    a.stop();
}
