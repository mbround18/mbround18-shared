//! Reading `pw-dump`, from made-up output in its shape.
#![cfg(feature = "pipewire")]
#![allow(clippy::unwrap_used)]

use mbr_audiotap::{Error, Policy, State, parse_streams};
use serde_json::{Value, json};

fn client(id: u64, props: &Value) -> Value {
    json!({ "id": id, "type": "PipeWire:Interface:Client", "info": { "props": props } })
}

fn node(id: u64, class: &str, state: &str, mut props: Value, levels: &Value) -> Value {
    props["media.class"] = class.into();
    props["object.serial"] = (id + 1000).into();
    json!({
        "id": id, "type": "PipeWire:Interface:Node",
        "info": { "state": state, "props": props, "params": { "Props": [levels] } }
    })
}

fn dump() -> Vec<u8> {
    let full =
        json!({ "volume": 1.0, "mute": false, "channelVolumes": [1.0, 1.0], "softMute": false });
    let out = "Stream/Output/Audio";
    serde_json::to_vec(&json!([
        { "id": 0, "type": "PipeWire:Interface:Core", "info": { "props": {} } },
        { "id": 1, "type": "PipeWire:Interface:Port", "info": null },
        client(10, &json!({ "pipewire.sec.pid": 500, "application.name": "game" })),
        client(11, &json!({ "pipewire.sec.pid": 77, "client.api": "pipewire-pulse", "application.process.id": "600" })),
        client(12, &json!({ "pipewire.sec.pid": 77, "client.api": "pipewire-pulse", "application.process.id": 2,
                            "pipewire.client.access": "flatpak", "pipewire.access.portal.app_id": "org.example.Tunes" })),
        node(20, "Audio/Sink", "running", json!({ "node.name": "spk", "node.description": "Speakers" }),
             &json!({ "volume": 1.0, "mute": true, "channelVolumes": [0.125, 0.125] })),
        node(30, out, "running", json!({ "client.id": 10, "node.driver-id": 20, "media.name": "battle.ogg" }), &full),
        node(31, out, "suspended", json!({ "client.id": 11, "application.name": "Player", "application.process.binary": "player" }),
             &json!({ "volume": 1.0, "mute": true, "channelVolumes": [0.027] })),
        node(32, out, "idle", json!({ "client.id": 12, "application.name": "Tunes" }), &full),
        node(33, "Stream/Input/Audio", "running", json!({ "client.id": 11, "application.name": "Player" }), &full),
        node(34, "Audio/Source", "running", json!({ "node.name": "microphone" }), &full),
    ]))
    .unwrap()
}

#[test]
fn only_output_streams_are_listed() {
    let ids: Vec<_> = parse_streams(&dump())
        .unwrap()
        .iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, [1030, 1031, 1032]);
}

#[test]
fn owner_level_and_device_are_read() {
    let streams = parse_streams(&dump()).unwrap();
    let game = &streams[0];
    assert_eq!((game.pid, game.app.as_str()), (Some(500), "game"));
    assert_eq!(game.title.as_deref(), Some("battle.ogg"));
    assert_eq!(
        (game.state, game.volume, game.muted),
        (State::Running, 100, false)
    );
    let speakers = game.device.as_ref().unwrap();
    assert_eq!(
        (speakers.name.as_str(), speakers.volume, speakers.muted),
        ("Speakers", 50, true)
    );

    let player = &streams[1];
    assert_eq!(
        player.pid,
        Some(600),
        "the program's own number, not the Pulse server's"
    );
    assert_eq!(
        (player.state, player.volume, player.muted),
        (State::Suspended, 30, true)
    );
    assert_eq!(player.device, None);
}

#[test]
fn a_number_from_inside_a_sandbox_is_not_used() {
    let tunes = &parse_streams(&dump()).unwrap()[2];
    assert_eq!(tunes.pid, None);
    assert_eq!(tunes.sandbox.as_deref(), Some("org.example.Tunes"));
    assert_eq!(tunes.state, State::Idle);
}

#[test]
fn an_app_with_a_microphone_open_is_noticed() {
    let streams = parse_streams(&dump()).unwrap();
    let inputs: Vec<_> = streams.iter().map(|s| s.uses_input).collect();
    assert_eq!(inputs, [false, true, false]);
    assert!(!Policy::default().allows(&streams[1]));
}

#[test]
fn other_output_is_an_error() {
    for bad in ["", "{}", "[1", "\"x\""] {
        assert!(matches!(
            parse_streams(bad.as_bytes()),
            Err(Error::Backend(_))
        ));
    }
    assert_eq!(
        parse_streams(b"[1, {}, {\"info\": 3}]").unwrap(),
        [] as [mbr_audiotap::Stream; 0]
    );
}
