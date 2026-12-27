//! Who may be listened to, and what is said when nothing is heard.
#![cfg(feature = "mem")]
#![allow(
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

mod common;

use std::time::Duration;

use common::{playing, sound, tone};
use mbr_audiotap::{Error, MAX_LISTEN, MemTap, Policy, State, Stream, Target, analyse, listen};

const SECOND: Duration = Duration::from_secs(1);

async fn refusal(tap: &MemTap, target: Target) -> Error {
    listen(tap, &Policy::default(), &target, SECOND)
        .await
        .unwrap_err()
}

#[tokio::test]
async fn each_target_reaches_its_own_stream() {
    let tap = MemTap::default()
        .with(playing(1, 100, "One"), sound(tone(440.0, 0.3, 2.0)))
        .with(playing(2, 201, "Two"), sound(tone(1000.0, 0.3, 2.0)))
        .with_child(150, 201)
        .with_child(200, 150);
    for (target, hz) in [
        (Target::Pid(100), 440.0),
        (Target::Pid(200), 1000.0),
        (Target::Stream(2), 1000.0),
        (Target::App("one".into()), 440.0),
    ] {
        let heard = listen(&tap, &Policy::default(), &target, SECOND)
            .await
            .unwrap();
        let a = analyse(&heard.samples);
        assert!((a.pitches[0].hz - hz).abs() < 2.0, "{target:?}: {a:?}");
        assert!((a.seconds - 1.0).abs() < 0.01 && !heard.ended_early);
    }
}

#[tokio::test]
async fn the_reasons_for_hearing_nothing_differ() {
    let quiet = || sound(vec![0.0; 48_000]);
    let paused = Stream {
        state: State::Suspended,
        ..playing(1, 100, "Paused")
    };
    let muted = Stream {
        muted: true,
        ..playing(2, 200, "Muted")
    };
    let down = Stream {
        volume: 0,
        ..playing(3, 300, "Down")
    };
    let tap = MemTap::default()
        .with(paused, quiet())
        .with(muted, quiet())
        .with(down, quiet())
        .with(playing(4, 400, "Silent"), quiet())
        .with(playing(5, 500, "Closed"), sound(Vec::new()));
    assert!(matches!(
        refusal(&tap, Target::Pid(9)).await,
        Error::NotFound(_)
    ));
    assert!(matches!(
        refusal(&tap, Target::Pid(100)).await,
        Error::NotPlaying {
            state: State::Suspended,
            ..
        }
    ));
    assert!(matches!(
        refusal(&tap, Target::Pid(200)).await,
        Error::Muted(_)
    ));
    assert!(matches!(
        refusal(&tap, Target::Pid(300)).await,
        Error::Muted(_)
    ));
    assert!(matches!(
        refusal(&tap, Target::Pid(500)).await,
        Error::Gone(_)
    ));
    let heard = listen(&tap, &Policy::default(), &Target::Pid(400), SECOND)
        .await
        .unwrap();
    assert!(analyse(&heard.samples).silent);
}

#[tokio::test]
async fn several_playing_streams_are_a_question() {
    let two = |id| Stream {
        title: Some(format!("Tab {id}")),
        ..playing(id, 100, "Browser")
    };
    let still = Stream {
        state: State::Idle,
        ..playing(3, 100, "Browser")
    };
    let tap = MemTap::default()
        .with(two(1), sound(tone(440.0, 0.3, 1.0)))
        .with(still, sound(Vec::new()));
    let browser = Target::App("browser".into());
    // One playing among idle ones is no question.
    let heard = listen(&tap, &Policy::default(), &browser, SECOND)
        .await
        .unwrap();
    assert_eq!(heard.stream.id, 1);
    let tap = tap.with(two(2), sound(Vec::new()));
    let said = refusal(&tap, browser).await.to_string();
    assert!(
        said.contains("stream 1 (Browser: Tab 1), stream 2 (Browser: Tab 2)"),
        "{said}"
    );
}

#[tokio::test]
async fn calls_are_private_unless_allowed() {
    let named = |app: &str| playing(1, 100, app);
    let in_a_call = Stream {
        uses_input: true,
        ..named("Firefox")
    };
    let sandboxed = Stream {
        sandbox: Some("com.discordapp.Discord".into()),
        ..named("app")
    };
    let binary = Stream {
        binary: Some("zoom.real".into()),
        ..named("app")
    };
    for stream in [
        in_a_call,
        sandboxed,
        binary,
        named("Microsoft Teams"),
        named("DISCORD"),
    ] {
        let app = stream.app.clone();
        let tap = MemTap::default().with(stream, sound(tone(440.0, 0.3, 1.0)));
        for target in [
            Target::Pid(100),
            Target::Stream(1),
            Target::App(app.clone()),
        ] {
            assert!(
                matches!(refusal(&tap, target).await, Error::Refused(_)),
                "{app}"
            );
        }
        let allowed = Policy::default().allow(app);
        listen(&tap, &allowed, &Target::Pid(100), SECOND)
            .await
            .unwrap();
    }
    assert!(Policy::default().allows(&named("Discordia Radio")));
    assert!(!Policy::default().allow("Slack").allows(&named("Discord")));
}

#[tokio::test]
async fn listening_has_a_limit() {
    let tap = MemTap::default().with(playing(1, 100, "One"), sound(tone(440.0, 0.3, 1.0)));
    for length in [Duration::ZERO, MAX_LISTEN + Duration::from_millis(1)] {
        let said = listen(&tap, &Policy::default(), &Target::Pid(100), length).await;
        assert!(matches!(said, Err(Error::Length)));
    }
    let heard = listen(&tap, &Policy::default(), &Target::Pid(100), MAX_LISTEN)
        .await
        .unwrap();
    assert!(heard.ended_early);
}
