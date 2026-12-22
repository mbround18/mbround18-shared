//! Placeholders in modifiers, and labels (spec 038), on scripted dice.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod common;

use common::{Faces, successes, total};
use mbr_dice::{
    AddModifier, Addend, AddendKind, Breakdown, DiceFormula, FormulaError, MAX_LABEL_LEN,
    PlaceholderBindings, Recorded, ReplayEdit, ResolutionKind, RollResolution, TermEdit, breakdown,
    replay, resolve, rewrite_dice_terms,
};

fn bind(values: &[(&str, f64)]) -> PlaceholderBindings {
    values
        .iter()
        .map(|(name, value)| ((*name).to_string(), *value))
        .collect()
}

fn try_roll(
    formula: &str,
    bindings: &PlaceholderBindings,
    faces: &[u32],
) -> Result<RollResolution, FormulaError> {
    let mut rng = Faces::new(faces);
    let roll = resolve(&DiceFormula::parse(formula)?, bindings, &mut rng)?;
    assert_eq!(rng.left(), 0, "{formula} left faces unused");
    Ok(roll)
}

fn roll(formula: &str, values: &[(&str, f64)], faces: &[u32]) -> RollResolution {
    try_roll(formula, &bind(values), faces).unwrap_or_else(|e| panic!("{formula}: {e}"))
}

fn labels(roll: &RollResolution) -> Vec<Option<&str>> {
    roll.dice.iter().map(|die| die.label.as_deref()).collect()
}

fn parse_error(formula: &str) -> usize {
    match DiceFormula::parse(formula) {
        Err(FormulaError::ParseError { position, .. }) => position,
        other => panic!("{formula}: {other:?}"),
    }
}

#[test]
fn a_modifier_takes_its_number_from_the_bindings() {
    type Case<'a> = (&'a str, &'a [(&'a str, f64)], &'a [u32], ResolutionKind);
    let cases: &[Case<'_>] = &[
        (
            "(POOL)d10cs>=(TARGET)",
            &[("POOL", 3.0), ("TARGET", 7.0)],
            &[7, 6, 10],
            successes(2),
        ),
        ("4d6kh(KEEP)", &[("KEEP", 3.0)], &[1, 4, 5, 6], total(15.0)),
        ("1d20ms(DC + 2)", &[("DC", 10.0)], &[15], successes(3)),
        (
            "1d6x(TIMES)=(FACE)",
            &[("TIMES", 1.0), ("FACE", 6.0)],
            &[6, 6],
            total(12.0),
        ),
        (
            "{1d6, 1d8, 1d10}kh(KEEP)",
            &[("KEEP", 2.0)],
            &[3, 5, 9],
            total(14.0),
        ),
    ];
    for (formula, values, faces, kind) in cases {
        assert_eq!(roll(formula, values, faces).kind, *kind, "{formula}");
    }
}

#[test]
fn every_modifier_rolls_as_if_the_number_were_written() {
    for (written, means, faces) in [
        ("3d6k(N)", "3d6k2", &[1, 2, 3][..]),
        ("3d6kl(N)", "3d6kl2", &[1, 2, 3]),
        ("3d6d(N)", "3d6d2", &[1, 2, 3]),
        ("3d6dh(N)", "3d6dh2", &[1, 2, 3]),
        ("4d6kh(N * 5)", "4d6kh10", &[1, 2, 3, 4]),
        ("1d6r(N)", "1d6r2", &[2, 5]),
        ("1d6r<(N)", "1d6r<2", &[1, 1]),
        ("1d6rr<=(N)", "1d6rr<=2", &[2, 1, 3]),
        ("1d6x(N)", "1d6x2", &[2, 2, 3]),
        ("1d6x (N)", "1d6x2", &[2, 3]),
        ("1d6x(N)=6", "1d6x2=6", &[6, 6, 6]),
        ("1d6x1=(N)", "1d6x1=2", &[2, 2]),
        ("1d6xo>(N)", "1d6xo>2", &[3, 6]),
        ("1d6xp>=(N + 3)", "1d6xp>=5", &[5, 1]),
        ("1d6!!(N)=6cs>=(N)", "1d6xs2=6cs>=2", &[6, 6, 6]),
        ("1d6!(N)", "1d6x2", &[2, 1]),
        ("1d6i(N)", "1d6i2", &[2, 5]),
        ("2d6min(N)max(N + 2)", "2d6min2max4", &[1, 6]),
        ("2d6min(NEG)", "2d6min-3", &[1, 6]),
        ("2d6ds(N)cf=(N)", "2d6ds2cf=2", &[2, 3]),
        ("2d6sf(N)", "2d6sf2", &[2, 3]),
        ("1d6ms(NEG)", "1d6ms-3", &[2]),
        ("4dF cs=(NEG + 2)", "4dF cs=-1", &[1, 1, 2, 3]),
        ("1d6cs>=(floor(HALF))", "1d6cs>=2", &[2]),
        ("1d6cs>=(HALF)", "1d6cs>=3", &[2]),
        ("1d6x(N)kh(N)", "1d6x2kh2", &[2, 1]),
    ] {
        let values = [("N", 2.0), ("NEG", -3.0), ("HALF", 2.5)];
        let (a, b) = (roll(written, &values, faces), roll(means, &[], faces));
        assert_eq!((a.dice, a.kind), (b.dice, b.kind), "{written}");
    }
}

/// Elsewhere a word that begins with a `d` is dice.
#[test]
fn a_name_in_a_modifier_may_begin_with_a_d() {
    let values = [("DC", 12.0), ("dex", 1.0), ("d", 2.0)];
    for (formula, faces, kind) in [
        ("1d20ms(DC)", &[15][..], successes(3)),
        ("1d20ms(10 + (dex))", &[15], successes(4)),
        ("2d20kh(dex)ms(DC)", &[15, 3], successes(3)),
        ("3d6kh(d) + 1dc", &[1, 2, 3, 2], total(6.0)),
    ] {
        assert_eq!(roll(formula, &values, faces).kind, kind, "{formula}");
    }
    assert!(DiceFormula::parse("4d6kh(d4)").is_err());
}

#[test]
fn flip_is_one_coin() {
    for (formula, means, faces) in [
        ("flip", "1dc", &[2][..]),
        ("Flip[call it]", "1dc", &[1]),
        ("1d20 + FLIP * 2", "1d20 + 1dc * 2", &[7, 2]),
        ("{flip, 1d4}kh1", "{1dc, 1d4}kh1", &[2, 3]),
        ("flip cs=1", "1dccs=1", &[2]),
        ("dcc1", "1dcc1", &[2]),
        ("(FLIPS)dc", "2dc", &[1, 2]),
    ] {
        let mut flipped = roll(formula, &[("FLIPS", 2.0)], faces);
        for die in &mut flipped.dice {
            die.label = None;
        }
        let plain = roll(means, &[], faces);
        assert_eq!(
            (flipped.dice, flipped.kind),
            (plain.dice, plain.kind),
            "{formula}"
        );
    }
    // A longer word is still a placeholder.
    assert_eq!(roll("flips", &[("flips", 2.0)], &[]).kind, total(2.0));
    let printed = rewrite_dice_terms("flip[a] + 1", |_| Some(TermEdit::default()));
    assert_eq!(printed.as_deref(), Ok("1dc[a] + 1"));
}

#[test]
fn a_coin_needs_its_count() {
    for (formula, position) in [
        ("dc", 0),
        ("1d20 + DC", 7),
        ("dckh1", 0),
        ("dc[a]", 0),
        ("(dc)d6", 1),
        ("3flip", 1),
    ] {
        assert_eq!(parse_error(formula), position, "{formula}");
    }
}

#[test]
fn a_number_that_cannot_be_used_is_an_error() {
    let missing = Err(FormulaError::MissingPlaceholder("KEEP".to_string()));
    for formula in ["4d6kh(KEEP)", "0d6kh(KEEP)", "{1d6, 1d8}kh(KEEP)"] {
        assert_eq!(try_roll(formula, &bind(&[]), &[]), missing, "{formula}");
    }

    for (formula, value) in [
        ("4d6kh(N)", -1.0),
        ("1d6x(N)=6", -1.0),
        ("{1d6, 1d8}dl(N)", -1.0),
        ("1d6min(N)", 4_294_967_296.0),
        ("1d6cs>=(N)", 1e300),
    ] {
        let rolled = try_roll(formula, &bind(&[("N", value)]), &[]);
        assert!(
            matches!(rolled, Err(FormulaError::ParseError { .. })),
            "{formula}: {rolled:?}"
        );
    }
    assert_eq!(
        try_roll("1d6cs>=(N)", &bind(&[("N", f64::NAN)]), &[]),
        Err(FormulaError::NonFiniteResult)
    );
    assert_eq!(
        try_roll("1d6cs>=(1 / N)", &bind(&[("N", 0.0)]), &[]),
        Err(FormulaError::DivisionByZero)
    );
}

#[test]
fn a_modifier_cannot_roll_dice_or_take_a_bare_name() {
    for (formula, position) in [
        ("4d6kh(1d4)", 5),
        ("4d6kh(2 + abs(-1d4))", 5),
        ("4d6cs>=({1, 2}kh1)", 7),
        ("1d6cs>=TARGET", 7),
        ("1d6min", 6),
        ("1d6kh()", 6),
        ("1d6eo(N)", 5),
        ("1d{N, 2}", 3),
        ("3dcc(N)", 4),
    ] {
        assert_eq!(parse_error(formula), position, "{formula}");
    }
}

#[test]
fn each_die_has_the_label_of_its_term() {
    let (fire, cold) = (Some("fire"), Some("cold"));
    for (formula, plain, faces, expected) in [
        (
            "2d6[fire] + 1d8[cold]",
            "2d6 + 1d8",
            &[3, 4, 8][..],
            vec![fire, fire, cold],
        ),
        (
            "2d20kh1[to hit]",
            "2d20kh1",
            &[4, 17],
            vec![Some("to hit"); 2],
        ),
        (
            "{2d8[fire], 1d6[cold]}kh1",
            "{2d8, 1d6}kh1",
            &[1, 2, 6],
            vec![fire, fire, cold],
        ),
        ("(2[x])d6[fire]", "2d6", &[1, 2], vec![fire, fire]),
        ("(1d4[cold])d6", "(1d4)d6", &[1, 2], vec![cold, None]),
        ("4dF [ fire ]", "4dF", &[1, 2, 3, 1], vec![fire; 4]),
        ("d%[fire]", "d%", &[40], vec![fire]),
        ("3dc[cold]", "3dc", &[1, 2, 2], vec![cold; 3]),
        ("1d6cs>=(5[x])[fire]", "1d6cs>=5", &[5], vec![fire]),
        ("1d6![feu, été 2!]", "1d6!", &[2], vec![Some("feu, été 2!")]),
    ] {
        let mut labelled = roll(formula, &[], faces);
        assert_eq!(labels(&labelled), expected, "{formula}");
        for die in &mut labelled.dice {
            die.label = None;
        }
        let plain = roll(plain, &[], faces);
        assert_eq!(
            (labelled.dice, labelled.kind),
            (plain.dice, plain.kind),
            "{formula}"
        );
    }
}

#[test]
fn a_misplaced_label_is_an_error() {
    for (formula, position) in [
        ("2d6[]", 3),
        ("2d6[  ]", 3),
        ("2d6[fire", 3),
        ("2d6[a[b]]", 3),
        ("2d6[a\nb]", 3),
        ("2d6[a][b]", 6),
        ("2d6[fire]kh1", 9),
        ("2d6[fire]!", 9),
        ("(2d6 + 1)[fire]", 9),
        ("(2)[fire]", 3),
        ("{2d6, 1d8}kh1[fire]", 13),
        ("floor(2)[fire]", 8),
        ("2[a]d6", 4),
        ("[fire]2d6", 0),
        ("1d{1[a], 2}", 4),
        ("2d6]", 3),
    ] {
        assert_eq!(parse_error(formula), position, "{formula}");
    }
    let label = |len| format!("1d6[{}]", "a".repeat(len));
    assert!(DiceFormula::parse(&label(MAX_LABEL_LEN)).is_ok());
    assert_eq!(parse_error(&label(MAX_LABEL_LEN + 1)), 3);
}

#[test]
fn an_explanation_carries_the_labels() {
    let formula = "2d6[fire] - STR[slashing] + 1";
    let values = [("STR", 2.0)];
    let rolled = roll(formula, &values, &[3, 4]);
    assert_eq!(rolled.kind, total(6.0));
    let part = |negative, kind, label: Option<&str>| Addend {
        negative,
        kind,
        label: label.map(str::to_string),
    };
    let constant = |value, placeholder: Option<&str>| AddendKind::Constant {
        value,
        placeholder: placeholder.map(str::to_string),
    };
    let expected = vec![
        part(false, AddendKind::Die { index: 0, value: 3 }, Some("fire")),
        part(false, AddendKind::Die { index: 1, value: 4 }, Some("fire")),
        part(true, constant(2.0, Some("STR")), Some("slashing")),
        part(false, constant(1.0, None), None),
    ];
    assert_eq!(
        breakdown(formula, &rolled, &bind(&values)),
        Some(Breakdown::Sum(expected))
    );

    let formula = "(POOL[x])d10cs>=(TARGET)[hits]";
    let values = [("POOL", 3.0), ("TARGET", 7.0)];
    let rolled = roll(formula, &values, &[7, 6, 10]);
    assert_eq!(
        breakdown(formula, &rolled, &bind(&values)),
        Some(Breakdown::Successes(vec![true, false, true]))
    );
    assert_eq!(breakdown(formula, &rolled, &bind(&values[..1])), None);
}

#[test]
fn a_replay_uses_the_bindings_and_labels_it_is_given() {
    let formula = "3d10cs>=(TARGET)[old]";
    let easy = bind(&[("TARGET", 7.0)]);
    let rolled = try_roll(formula, &easy, &[7, 6, 10]).unwrap();
    let stored: RollResolution =
        serde_json::from_str(&serde_json::to_string(&rolled).unwrap()).unwrap();
    assert_eq!(stored, rolled);

    let again = |bindings, reshaped| {
        let recorded = Recorded {
            formula,
            bindings,
            resolution: &stored,
        };
        replay(recorded, reshaped, ReplayEdit::None, &mut Faces::new(&[])).unwrap()
    };
    assert_eq!(again(&easy, None), rolled);
    let hard = bind(&[("TARGET", 8.0)]);
    assert_eq!(again(&hard, None).kind, successes(1));
    let renamed = again(&easy, Some("3d10cs>=(TARGET)[new]"));
    assert_eq!(labels(&renamed), [Some("new"); 3]);
    let removed = again(&easy, Some("3d10cs>=(TARGET)"));
    assert_eq!(labels(&removed), [None; 3]);
}

#[test]
fn a_die_without_a_label_is_stored_as_before() {
    let json = serde_json::to_string(&roll("1d6", &[], &[4]).dice).unwrap();
    assert_eq!(
        json,
        r#"[{"sides":{"Numeric":6},"rolls":[4],"steps":[],"kept":true,"final_value":4}]"#
    );
}

#[test]
fn rewriting_keeps_expressions_and_labels() {
    let advantage = rewrite_dice_terms("1d20ms(DC)[to hit]", |term| {
        assert_eq!(term.label.as_deref(), Some("to hit"));
        Some(TermEdit {
            count: Some(2),
            add: vec![AddModifier::KeepHighest(1)],
        })
    });
    assert_eq!(advantage.as_deref(), Ok("2d20kh1ms(DC)[to hit]"));

    for (written, printed) in [
        ("1d6x(N)=6", "1d6x(N)=6"),
        ("1d6x( N+1 )", "1d6x(N + 1)"),
        ("1d6x=(N)", "1d6x(N)"),
        ("4dF cs>=(-N)[ a b ]", "4dF cs>=(-N)[a b]"),
        ("4dF[a]", "4dF[a]"),
        ("{1d6[a], N[b]}kh(N)", "{1d6[a], N[b]}kh(N)"),
        ("(2[a])d6 - 3[b]", "(2[a])d6 - 3[b]"),
        ("-(N[a])*2", "-N[a] * 2"),
    ] {
        let out = rewrite_dice_terms(written, |_| Some(TermEdit::default()));
        assert_eq!(
            out.as_deref(),
            Ok(if written.contains('d') {
                printed
            } else {
                written
            }),
            "{written}"
        );
    }
}
