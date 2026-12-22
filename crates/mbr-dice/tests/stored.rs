//! Rolls stored by earlier versions still load, and replay by today's rules.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod common;

use common::{Faces, roll, total};
use mbr_dice::{PlaceholderBindings, Recorded, ReplayEdit, RollResolution, replay};

fn replayed(formula: &str, stored: &str, edit: ReplayEdit, faces: &[u32]) -> RollResolution {
    let resolution: RollResolution = serde_json::from_str(stored).unwrap();
    let bindings = PlaceholderBindings::new();
    let recorded = Recorded {
        formula,
        bindings: &bindings,
        resolution: &resolution,
    };
    replay(recorded, None, edit, &mut Faces::new(faces)).unwrap()
}

#[test]
fn a_record_without_steps_reads_extra_rolls_as_rerolls() {
    let stored = r#"{"formula":"1d6r1","dice":[{"sides":{"Numeric":6},"rolls":[1,4],"kept":true,
        "final_value":4}],"kind":{"Total":4.0}}"#;
    let resolution: RollResolution = serde_json::from_str(stored).unwrap();
    assert_eq!(resolution.dice[0].counted(), [4]);
    assert_eq!(
        replayed("1d6r1", stored, ReplayEdit::None, &[]).kind,
        total(4.0)
    );
    assert_eq!(
        replayed("1d6r1", stored, ReplayEdit::RerollDie(0), &[6]).kind,
        total(6.0)
    );
}

#[test]
fn an_exploded_record_replays_as_the_sum() {
    // Stored when an exploded die was worth only its last roll.
    let stored = r#"{"formula":"1d6x","dice":[{"sides":{"Numeric":6},"rolls":[6,3],
        "steps":["Explode"],"kept":true,"final_value":3}],"kind":{"Total":3.0}}"#;
    assert_eq!(
        replayed("1d6x", stored, ReplayEdit::None, &[]).kind,
        total(9.0)
    );
}

#[test]
fn a_rerolled_die_shows_only_its_new_face() {
    let stored = serde_json::to_string(&roll("2d6x", &[6, 3, 2])).unwrap();
    let out = replayed("2d6x", &stored, ReplayEdit::RerollDie(0), &[6]);
    assert_eq!(out.dice[0].rolls, [6, 3, 6]);
    assert_eq!(out.dice[0].final_value, 6);
    assert_eq!(out.kind, total(8.0));
}

#[test]
fn the_stored_shape_is_fixed() {
    assert_eq!(
        serde_json::to_value(roll("1d6r1x + 3", &[1, 6, 3])).unwrap(),
        serde_json::json!({
            "formula": "1d6r1x + 3",
            "dice": [{
                "sides": {"Numeric": 6},
                "rolls": [1, 6, 3],
                "steps": ["Reroll", "Explode"],
                "kept": true,
                "final_value": 9,
            }],
            "kind": {"Total": 12.0},
        })
    );
}
