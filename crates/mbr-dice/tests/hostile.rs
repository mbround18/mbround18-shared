//! Formulas from strangers: every one gives a result or an error, on a small stack.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod common;

use common::Faces;
use mbr_dice::{
    AddModifier, DiceFormula, FormulaError, MAX_FORMULA_LEN, MAX_ITERATIONS_PER_DIE, MAX_NESTING,
    MAX_TOTAL_DICE, PlaceholderBindings, Recorded, ReplayEdit, ResolutionKind, RollResolution,
    TermEdit, breakdown, replay, resolve, rewrite_dice_terms,
};
use rand_chacha::ChaCha20Rng;
use rand_core::{Rng, SeedableRng};

fn seeded(seed: u64) -> ChaCha20Rng {
    ChaCha20Rng::seed_from_u64(seed)
}

fn try_roll(formula: &str) -> Result<ResolutionKind, FormulaError> {
    let bindings = PlaceholderBindings::from([
        ("STAT".to_string(), 3.0),
        ("NEG".to_string(), -2.5),
        ("HUGE".to_string(), f64::MAX),
        ("INF".to_string(), f64::INFINITY),
        ("NAN".to_string(), f64::NAN),
    ]);
    resolve(&DiceFormula::parse(formula)?, &bindings, &mut seeded(1)).map(|roll| roll.kind)
}

fn is_parse_error(formula: &str) -> bool {
    matches!(try_roll(formula), Err(FormulaError::ParseError { .. }))
}

/// Runs `f` on the stack size a server's worker threads have.
fn on_a_small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn deep_nesting_is_an_error() {
    on_a_small_stack(|| {
        for (open, close) in [
            ("(", ")"),
            ("-", ""),
            ("abs(", ")"),
            ("{", "}"),
            ("1d(", ")"),
        ] {
            for depth in [200_000, 400, MAX_NESTING + 1] {
                let formula = format!("{}1{}", open.repeat(depth), close.repeat(depth));
                assert!(is_parse_error(&formula), "{open} x {depth}");
            }
        }
    });
}

#[test]
fn a_formula_at_every_limit_still_works() {
    on_a_small_stack(|| {
        let deepest = format!("{}1{}", "(".repeat(MAX_NESTING), ")".repeat(MAX_NESTING));
        assert_eq!(try_roll(&deepest), Ok(ResolutionKind::Total(1.0)));

        let widest = format!("1d6{}", "+1".repeat((MAX_FORMULA_LEN - 3) / 2));
        assert!(try_roll(&widest).is_ok());
        let bindings = PlaceholderBindings::new();
        let parsed = DiceFormula::parse(&widest).unwrap();
        let roll = resolve(&parsed, &bindings, &mut seeded(1)).unwrap();
        assert!(breakdown(&widest, &roll, &bindings).is_some());
        // Printed with spaces it is over the length limit, which is an error and not a formula
        // that can't be read back.
        assert!(rewrite_dice_terms(&widest, |_| Some(TermEdit::default())).is_err());

        assert!(is_parse_error(&"1".repeat(MAX_FORMULA_LEN + 1)));
    });
}

#[test]
fn numbers_never_wrap() {
    assert_eq!(
        try_roll("4294967297d6"),
        Err(FormulaError::DiceCountExceeded)
    );
    assert_eq!(
        try_roll("99999999999999999999d6"),
        Err(FormulaError::DiceCountExceeded)
    );
    for formula in [
        "1d4294967296",
        "1d0",
        "1d(-6)",
        "(-1)d6",
        "1d6min4294967296",
        &"9".repeat(400),
    ] {
        assert!(is_parse_error(formula), "{formula}");
    }
    assert!(try_roll("1d4294967295").is_ok());
    assert!(try_roll("1000d4294967295ms4294967295").is_ok());
    for formula in ["INF", "NAN", "1d6 + INF", "(INF)d6", "1d(NAN)", "HUGE * 2"] {
        assert_eq!(
            try_roll(formula),
            Err(FormulaError::NonFiniteResult),
            "{formula}"
        );
    }
}

#[test]
fn limits_on_dice_hold_across_the_whole_formula() {
    let most = MAX_TOTAL_DICE;
    assert!(try_roll(&format!("{most}d6")).is_ok());
    for formula in [
        format!("{}d6", most + 1),
        format!("{most}d6 + 1d6"),
        format!("{most}d1r1"),
    ] {
        assert_eq!(
            try_roll(&formula),
            Err(FormulaError::DiceCountExceeded),
            "{formula}"
        );
    }
}

#[test]
fn an_endless_chain_is_an_error_and_a_limited_one_is_not() {
    for formula in ["1d6x>=1", "1d6rr>=1", "1d1x", "1d1x101=1"] {
        assert_eq!(
            try_roll(formula),
            Err(FormulaError::IterationCapExceeded),
            "{formula}"
        );
    }
    let most = MAX_ITERATIONS_PER_DIE;
    assert_eq!(
        try_roll(&format!("1d1x{most}=1")),
        Ok(ResolutionKind::Total(f64::from(most) + 1.0))
    );
}

#[test]
fn a_recording_that_cannot_be_real_is_refused() {
    let bindings = PlaceholderBindings::new();
    let good = resolve(
        &DiceFormula::parse("2d6").unwrap(),
        &bindings,
        &mut Faces::new(&[1, 2]),
    )
    .unwrap();
    for rolls in [
        vec![],
        vec![0],
        vec![7],
        vec![i64::MAX, i64::MAX],
        vec![3, -1],
    ] {
        let mut resolution = good.clone();
        resolution.dice[1].rolls = rolls;
        let recorded = Recorded {
            formula: "2d6",
            bindings: &bindings,
            resolution: &resolution,
        };
        for edit in [ReplayEdit::None, ReplayEdit::RerollDie(1)] {
            assert!(matches!(
                replay(recorded, None, edit, &mut seeded(1)),
                Err(FormulaError::ReplayMismatch(_))
            ));
        }
    }
}

/// Strings pieces of notation together at random, so most formulas are nearly right.
/// `extra` joins the pieces after the first.
fn generated(rng: &mut ChaCha20Rng, extra: &[&str]) -> String {
    const PIECES: [&str; 64] = [
        "1d6",
        "2d20",
        "4dF",
        "3dc",
        "3dcc1",
        "(2d4)d8",
        "1d(1d20)",
        "40d6",
        "0d6",
        "d20",
        "d",
        "kh",
        "kl2",
        "k3",
        "dh1",
        "dl",
        "d1",
        "r1",
        "rr2",
        "r<3",
        "x",
        "x6",
        "x3=6",
        "x>=5",
        "xo",
        "xo>2",
        "min2",
        "max5",
        "max=",
        "cs",
        "cs>=5",
        "cf1",
        "df=1",
        "sf<2",
        "eo",
        "odd",
        "even",
        "ms10",
        "ms",
        " + ",
        "-",
        " * ",
        "/",
        "(",
        ")",
        "(",
        ")",
        "{",
        "}",
        ", ",
        "floor(",
        "abs(",
        "STAT",
        "NEG",
        "HUGE",
        "NAN",
        "0",
        "1",
        "7",
        "2.5",
        "4294967295",
        "4294967296",
        "=",
        "é",
    ];
    let pick = |rng: &mut ChaCha20Rng, n: usize| rng.next_u32() as usize % n;
    let mut out = String::new();
    // Start with dice more often than not, so that plenty of these roll.
    if pick(rng, 4) > 0 {
        out.push_str(PIECES[pick(rng, 10)]);
    }
    for _ in 0..pick(rng, 7) {
        let i = pick(rng, PIECES.len() + extra.len());
        out.push_str(PIECES.get(i).unwrap_or_else(|| &extra[i - PIECES.len()]));
    }
    out
}

#[test]
fn no_generated_formula_panics_or_breaks_a_limit() {
    let rolled = check_generated(36, 40_000, &[]);
    assert!(rolled > 10_000, "only {rolled} formulas rolled");
}

#[test]
fn nor_does_one_with_the_notation_of_037() {
    // Several times each, so that most formulas have some.
    let added = [
        "d%",
        "2d%",
        "!",
        "!!",
        "!p",
        "!>=5",
        "!2=6",
        "xp",
        "xp>=5",
        "xs",
        "xs3=6",
        "ds",
        "ds>=5",
        "i",
        "i1",
        "i<3",
        "d{0,0,1,1,2,3}",
        "3d{-1,0,1}",
        "2d{5}",
        "d{",
        "%",
    ]
    .repeat(8);
    let rolled = check_generated(37, 100_000, &added);
    assert!(rolled > 10_000, "only {rolled} formulas rolled");
}

/// Answers how many formulas rolled, not counting those without a piece of `added` when there
/// are any.
fn check_generated(seed: u64, formulas: u32, added: &[&str]) -> u32 {
    let bindings = PlaceholderBindings::from([
        ("STAT".to_string(), 3.0),
        ("NEG".to_string(), -2.5),
        ("HUGE".to_string(), f64::MAX),
        ("NAN".to_string(), f64::NAN),
    ]);
    let mut rng = seeded(seed);
    let mut rolled = 0;
    for _ in 0..formulas {
        let formula = generated(&mut rng, added);
        let Ok(parsed) = DiceFormula::parse(&formula) else {
            continue;
        };

        let seed = u64::from(rng.next_u32());
        if check_one(&formula, &parsed, &bindings, seed).is_ok()
            && (added.is_empty() || added.iter().any(|piece| formula.contains(piece)))
        {
            rolled += 1;
        }
    }
    rolled
}

/// Rolls a formula and checks what must hold for every one.
fn check_one(
    formula: &str,
    parsed: &DiceFormula,
    bindings: &PlaceholderBindings,
    seed: u64,
) -> Result<RollResolution, FormulaError> {
    // Printing and reading back changes nothing.
    let printed = rewrite_dice_terms(formula, |_| Some(TermEdit::default()))
        .unwrap_or_else(|e| panic!("{formula}: {e}"));
    let first = resolve(parsed, bindings, &mut seeded(seed));
    let again = resolve(
        &DiceFormula::parse(&printed).unwrap(),
        bindings,
        &mut seeded(seed),
    );
    // Printing puts modifiers in order, so when two numbers are wrong the other may come first.
    assert_eq!(
        first.as_ref().ok().map(|roll| (&roll.dice, roll.kind)),
        again.as_ref().ok().map(|roll| (&roll.dice, roll.kind)),
        "{formula} printed as {printed}"
    );

    let roll = first?;
    let drawn: usize = roll.dice.iter().map(|die| die.rolls.len()).sum();
    assert!(drawn <= MAX_TOTAL_DICE as usize, "{formula}");
    if let ResolutionKind::Total(total) = roll.kind {
        assert!(total.is_finite(), "{formula}");
    }

    // A replay that changes nothing draws nothing and gives the same roll.
    let recorded = Recorded {
        formula,
        bindings,
        resolution: &roll,
    };
    let same = replay(recorded, None, ReplayEdit::None, &mut Faces::new(&[]));
    assert_eq!(same.as_ref(), Ok(&roll), "{formula}");
    let _ = breakdown(formula, &roll, bindings);
    let _ = replay(recorded, None, ReplayEdit::RerollDie(0), &mut seeded(seed));
    Ok(roll)
}

/// Each generated formula is also written without what 038 added: its numbers written out and its
/// labels removed. When both roll, they roll the same.
#[test]
fn placeholders_and_labels_change_nothing_else() {
    let pairs = [
        ("kh(STAT)", "kh3"),
        ("kl(STAT - 1)", "kl2"),
        ("d(1)", "d1"),
        ("dh(floor(STAT / 2))", "dh1"),
        ("r(STAT)", "r3"),
        ("rr<(STAT)", "rr<3"),
        ("x(STAT)", "x3"),
        ("x(STAT)=6", "x3=6"),
        ("!>=(STAT + 2)", "!>=5"),
        ("xp(STAT)=(STAT * 2)", "xp3=6"),
        ("xs(STAT)", "xs3"),
        ("i<(STAT)", "i<3"),
        ("min(NEG)", "min-3"),
        ("max(STAT[most])", "max3"),
        ("cs>=(STAT)", "cs>=3"),
        ("ds(STAT)", "ds3"),
        ("cf=(1)", "cf=1"),
        ("ms(NEG)", "ms-3"),
        ("kh(NEG)", "kh0"),
        ("cs>=(HUGE)", "cs"),
        ("cs>=(NAN)", "cs"),
        ("kh(1d4)", "kh1"),
        ("[a]", ""),
        ("[b] + ", " + "),
        ("[fire damage]", ""),
        ("[", ""),
        ("[]", ""),
        ("2d6[a]", "2d6"),
        ("STAT[b]", "STAT"),
    ];
    let bindings = PlaceholderBindings::from([
        ("STAT".to_string(), 3.0),
        ("NEG".to_string(), -2.5),
        ("HUGE".to_string(), f64::MAX),
        ("NAN".to_string(), f64::NAN),
    ]);
    // Several times each, so that most formulas have some. The marks can't be part of a formula.
    let marks: Vec<String> = (0..pairs.len()).map(|i| format!("<<{i}>>")).collect();
    let extra: Vec<&str> = marks.iter().map(String::as_str).collect();
    let extra = extra.repeat(6);
    let fill = |template: &str, added: bool| {
        let mut out = template.to_string();
        for (mark, (new, old)) in marks.iter().zip(pairs) {
            out = out.replace(mark, if added { new } else { old });
        }
        out
    };

    let mut rng = seeded(38);
    let mut compared = 0;
    for _ in 0..200_000 {
        let template = generated(&mut rng, &extra);
        let formula = fill(&template, true);
        let Ok(parsed) = DiceFormula::parse(&formula) else {
            continue;
        };
        if !template.contains("<<") {
            continue;
        }
        let seed = u64::from(rng.next_u32());
        let Ok(mut roll) = check_one(&formula, &parsed, &bindings, seed) else {
            continue;
        };
        compared += 1;
        let plain = fill(&template, false);
        let expected = resolve(
            &DiceFormula::parse(&plain).unwrap_or_else(|e| panic!("{plain}: {e}")),
            &bindings,
            &mut seeded(seed),
        )
        .unwrap_or_else(|e| panic!("{plain}: {e}"));
        for die in &mut roll.dice {
            die.label = None;
        }
        assert_eq!(
            (roll.dice, roll.kind),
            (expected.dice, expected.kind),
            "{formula} against {plain}"
        );
    }
    assert!(compared > 10_000, "only {compared} formulas rolled");
}

#[test]
fn an_edit_past_a_limit_is_an_error() {
    let edit = |add| {
        rewrite_dice_terms("1d6", |_| {
            Some(TermEdit {
                count: None,
                add: vec![add],
            })
        })
    };
    assert_eq!(edit(AddModifier::Min(-2)).as_deref(), Ok("1d6min-2"));
    assert!(edit(AddModifier::Min(i64::MIN)).is_err());
    assert!(edit(AddModifier::RerollOnceEq(i64::MAX)).is_err());
}

#[test]
fn faces_come_up_evenly() {
    let formula = DiceFormula::parse("1000d6").unwrap();
    let mut seen = [0_u32; 6];
    let mut rng = seeded(6);
    for _ in 0..60 {
        let roll = resolve(&formula, &PlaceholderBindings::new(), &mut rng).unwrap();
        for die in roll.dice {
            seen[usize::try_from(die.final_value - 1).unwrap()] += 1;
        }
    }
    assert!(
        seen.iter().all(|count| (9_600..=10_400).contains(count)),
        "{seen:?}"
    );
}
