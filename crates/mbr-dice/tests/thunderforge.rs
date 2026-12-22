//! The `ThunderForge` dialect against rolls recorded from `thunderforge-dice` itself.
//!
//! In `fixtures/thunderforge.json` a roll reads `result: die die`. A die is its rolls, joined by
//! `>` for a reroll and `+` for an explosion, then `=` and what it is worth when that isn't its
//! only roll, then `~` when it was dropped.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod common;

use std::fmt::Write as _;

use common::Faces;
use mbr_dice::{
    AddModifier, ChainStep, DiceFormula, DieOutcome, FormulaError, Limits, ParseOptions,
    PlaceholderBindings, Recorded, ReplayEdit, ResolutionKind, RollResolution, TermEdit,
    breakdown_with, replay_with, resolve, rewrite_dice_terms_with,
};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use serde_json::Value;

const THUNDERFORGE: ParseOptions = ParseOptions::THUNDERFORGE;

fn table() -> (Value, PlaceholderBindings) {
    let table: Value = serde_json::from_str(include_str!("../fixtures/thunderforge.json")).unwrap();
    let bindings = serde_json::from_value(table["bindings"].clone()).unwrap();
    (table, bindings)
}

fn parse(formula: &str) -> Result<DiceFormula, FormulaError> {
    DiceFormula::parse_with(formula, THUNDERFORGE)
}

/// Rolls `formula` in the dialect on exactly these faces.
fn roll(formula: &str, faces: &[u32]) -> RollResolution {
    let mut rng = Faces::new(faces);
    let roll = resolve(
        &parse(formula).unwrap(),
        &PlaceholderBindings::new(),
        &mut rng,
    );
    assert_eq!(rng.left(), 0, "{formula} left faces unused");
    roll.unwrap()
}

fn show(roll: &RollResolution) -> String {
    let mut out = match roll.kind {
        ResolutionKind::Total(total) => format!("{total}:"),
        ResolutionKind::SuccessCount(count) => format!("{count} hits:"),
    };
    for die in &roll.dice {
        write!(out, " {}", die.rolls[0]).unwrap();
        for (roll, step) in die.rolls[1..].iter().zip(&die.steps) {
            let mark = if *step == ChainStep::Reroll { '>' } else { '+' };
            write!(out, "{mark}{roll}").unwrap();
        }
        if die.rolls != [die.final_value] {
            write!(out, "={}", die.final_value).unwrap();
        }
        if !die.kept {
            out.push('~');
        }
    }
    out
}

#[test]
fn every_recorded_formula_rolls_the_same() {
    let (table, bindings) = table();
    let rolls = table["rolls"].as_object().unwrap();
    assert!(rolls.len() >= 200);
    for (formula, expected) in rolls {
        let parsed = parse(formula).unwrap_or_else(|e| panic!("{formula}: {e}"));
        for (seed, expected) in (0..).zip(expected.as_array().unwrap()) {
            let roll = resolve(&parsed, &bindings, &mut ChaCha20Rng::seed_from_u64(seed));
            let shown = roll.map_or_else(|_| "error".to_string(), |roll| show(&roll));
            assert_eq!(shown, expected.as_str().unwrap(), "{formula}, seed {seed}");
        }
    }
}

#[test]
fn what_was_refused_still_is() {
    for formula in table().0["refused"].as_array().unwrap() {
        let formula = formula.as_str().unwrap();
        assert!(parse(formula).is_err(), "{formula:?}");
    }
}

#[test]
fn stored_rolls_load_replay_and_explain_the_same() {
    let (table, bindings) = table();
    for case in table["stored"].as_array().unwrap() {
        let json = &case["json"];
        let roll: RollResolution = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&roll).unwrap(), *json);
        let natural: Vec<i64> = roll.dice.iter().map(DieOutcome::natural_value).collect();
        assert_eq!(serde_json::to_value(natural).unwrap(), case["natural"]);

        let explained = breakdown_with(&roll.formula, &roll, &bindings, THUNDERFORGE);
        let explained = format!("{explained:?}").replace(", label: None", "");
        assert_eq!(explained, case["breakdown"].as_str().unwrap());

        let recorded = Recorded {
            formula: &roll.formula,
            bindings: &bindings,
            resolution: &roll,
        };
        let again = replay_with(
            recorded,
            None,
            ReplayEdit::None,
            &mut Faces::new(&[]),
            THUNDERFORGE,
        );
        assert_eq!(again.unwrap(), roll);
    }
}

#[test]
fn a_roll_stored_without_steps_loads_and_explains() {
    let json = r#"{"formula":"2d6xcs>=8","dice":[
        {"sides":{"Numeric":6},"rolls":[6,3],"kept":true,"final_value":9},
        {"sides":{"Numeric":6},"rolls":[2],"kept":true,"final_value":2}
    ],"kind":{"SuccessCount":1}}"#;
    let roll: RollResolution = serde_json::from_str(json).unwrap();
    let mut expected: Value = serde_json::from_str(json).unwrap();
    for die in expected["dice"].as_array_mut().unwrap() {
        die["steps"] = Value::Array(Vec::new());
    }
    assert_eq!(serde_json::to_value(&roll).unwrap(), expected);
    let explained = breakdown_with(
        &roll.formula,
        &roll,
        &PlaceholderBindings::new(),
        THUNDERFORGE,
    );
    assert_eq!(format!("{explained:?}"), "Some(Successes([true, false]))");
}

#[test]
fn a_natural_value_is_what_the_die_showed() {
    for (formula, faces, natural, worth) in [
        ("1d6min3", &[1][..], 1, 3),
        ("1d6x", &[6, 6, 2], 14, 14),
        ("1d6r1x", &[1, 6, 2], 8, 8),
        ("1d6xmax7", &[6, 5], 11, 7),
        ("1d6xp", &[6, 5], 10, 10),
        ("1d6i", &[1, 4], -3, -3),
        ("1d6imin0", &[1, 4], -3, 0),
    ] {
        let die = &roll(formula, faces).dice[0];
        assert_eq!(
            (die.natural_value(), die.final_value),
            (natural, worth),
            "{formula}"
        );
    }
}

#[test]
fn newer_notation_works_in_the_dialect() {
    let result = |formula, faces: &[u32]| roll(formula, faces).kind;
    assert_eq!(result("flip", &[2]), ResolutionKind::Total(1.0));
    assert_eq!(result("d%", &[73]), ResolutionKind::Total(73.0));
    assert_eq!(result("2d6! + 1", &[6, 1, 2]), ResolutionKind::Total(10.0));
    assert_eq!(result("3d6k2", &[1, 5, 4]), ResolutionKind::Total(9.0));
    // Counting tests the die's whole worth, 6 + 4 - 1.
    assert_eq!(
        result("1d6xpcs>=9", &[6, 4]),
        ResolutionKind::SuccessCount(1)
    );
    // After `xs` a bare `cs` is the highest face or more.
    assert_eq!(result("1d6xscs", &[6, 4]), ResolutionKind::SuccessCount(1));
    assert_eq!(result("1d6xcs", &[6, 4]), ResolutionKind::SuccessCount(0));
    assert_eq!(
        roll("1d8[fire]", &[3]).dice[0].label.as_deref(),
        Some("fire")
    );
    assert!(parse("{1d6}xp").is_err());
}

#[test]
fn the_default_dialect_is_untouched() {
    let kind = |options| {
        let formula = DiceFormula::parse_with("1d6xcs", options).unwrap();
        let mut rng = Faces::new(&[6, 4]);
        resolve(&formula, &PlaceholderBindings::new(), &mut rng)
            .unwrap()
            .kind
    };
    assert_eq!(
        kind(ParseOptions::default()),
        ResolutionKind::SuccessCount(1)
    );
    assert_eq!(kind(THUNDERFORGE), ResolutionKind::SuccessCount(0));
    assert!(DiceFormula::parse("4d6x5.5").is_err());
    assert!(DiceFormula::parse("dc").is_err());
}

#[test]
fn a_formula_is_measured_in_characters() {
    let of = |len: usize| format!("1{}", "\u{2003}".repeat(len - 1));
    assert!(parse(&of(1_000)).is_ok());
    let error = parse(&of(1_001)).unwrap_err();
    assert!(
        error.to_string().contains("at most 1000 characters"),
        "{error}"
    );
}

#[test]
fn every_way_to_nest_stops_at_the_depth_limit() {
    // Each is as deep as its number says.
    let shapes: [fn(usize) -> String; 6] = [
        |n| format!("{}1{}", "(".repeat(n - 1), ")".repeat(n - 1)),
        |n| format!("{}1", "-".repeat(n - 1)),
        |n| format!("1{}", "+1".repeat(n - 1)),
        |n| format!("1{}", "*1".repeat(n - 1)),
        |n| format!("{}1{}", "floor(".repeat(n - 1), ")".repeat(n - 1)),
        |n| format!("{}1{}", "{".repeat(n - 1), "}".repeat(n - 1)),
    ];
    for shape in shapes {
        assert!(parse(&shape(32)).is_ok(), "{}", shape(32));
        let error = parse(&shape(33)).unwrap_err();
        assert!(error.to_string().contains("at most 32 levels"), "{error}");
    }
}

#[test]
fn deep_input_is_refused_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            for open in ["(", "-", "1+", "1*", "floor(", "{", "d(", "1d6x(", "2d6kh("] {
                let deep = open.repeat(1_000 / open.len());
                assert!(parse(&deep).is_err(), "{open}");
                assert!(parse(&format!("{}1", open.repeat(400 / open.len()))).is_err());
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn dice_over_a_limit_are_refused() {
    let try_roll = |formula: &str, options| {
        let formula = DiceFormula::parse_with(formula, options).unwrap();
        resolve(
            &formula,
            &PlaceholderBindings::new(),
            &mut ChaCha20Rng::seed_from_u64(1),
        )
    };
    assert!(try_roll("1d10000", THUNDERFORGE).is_ok());
    let error = try_roll("1d10001", THUNDERFORGE).unwrap_err();
    assert!(error.to_string().contains("between 1 and 10000"), "{error}");
    assert!(try_roll("1d10001", ParseOptions::default()).is_ok());
    assert!(try_roll("1000d6", THUNDERFORGE).is_ok());
    for formula in ["1001d6", "4294967297d6"] {
        let error = try_roll(formula, THUNDERFORGE).unwrap_err();
        assert_eq!(error, FormulaError::DiceCountExceeded, "{formula}");
    }

    let with = |limits| ParseOptions {
        limits,
        ..ParseOptions::default()
    };
    let few = with(Limits {
        max_dice: 3,
        max_chain: 2,
        ..Limits::default()
    });
    assert!(try_roll("3d6", few).is_ok());
    assert_eq!(try_roll("4d6", few), Err(FormulaError::DiceCountExceeded));
    assert_eq!(
        try_roll(
            "1d1x",
            with(Limits {
                max_chain: 2,
                ..Limits::default()
            })
        ),
        Err(FormulaError::IterationCapExceeded)
    );
    // A limit can't be raised past the crate's own.
    let more = with(Limits {
        max_len: usize::MAX,
        max_dice: u32::MAX,
        max_chain: u32::MAX,
        ..Limits::default()
    });
    assert_eq!(
        try_roll("1001d6", more),
        Err(FormulaError::DiceCountExceeded)
    );
    assert_eq!(
        try_roll("1d1x", more),
        Err(FormulaError::IterationCapExceeded)
    );
    assert!(DiceFormula::parse_with(&" ".repeat(1_001), more).is_err());
}

#[test]
fn a_rewritten_formula_keeps_its_meaning() {
    let edit = |formula| {
        rewrite_dice_terms_with(
            formula,
            |_| {
                Some(TermEdit {
                    count: Some(2),
                    add: vec![AddModifier::KeepHighest(1)],
                })
            },
            THUNDERFORGE,
        )
    };
    assert_eq!(edit("dc").unwrap(), "2dc kh1");
    assert_eq!(edit("1d6xod").unwrap(), "2d6x kh1od");
    assert_eq!(edit("1d6cs>=4.5ms2.5").unwrap(), "2d6kh1ms2");
    let deep = "1d6".to_string() + &"+1".repeat(31);
    assert!(edit(&deep).is_err());
}
