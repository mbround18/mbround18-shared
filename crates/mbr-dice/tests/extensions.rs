//! The notation added by spec 037, on scripted dice: its scenarios and edge cases.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod common;

use common::{Faces, roll, successes, total};
use mbr_dice::{
    AddendKind, Breakdown, ChainStep, DiceFormula, DieSides, FormulaError, MAX_LISTED_FACES,
    PlaceholderBindings, Recorded, ReplayEdit, RollResolution, TermEdit, breakdown, replay,
    resolve, rewrite_dice_terms,
};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;

fn seeded(seed: u64) -> ChaCha20Rng {
    ChaCha20Rng::seed_from_u64(seed)
}

const fn recorded<'a>(
    formula: &'a str,
    bindings: &'a PlaceholderBindings,
    resolution: &'a RollResolution,
) -> Recorded<'a> {
    Recorded {
        formula,
        bindings,
        resolution,
    }
}

fn parse_error(formula: &str) -> usize {
    match DiceFormula::parse(formula) {
        Err(FormulaError::ParseError { position, .. }) => position,
        other => panic!("{formula}: {other:?}"),
    }
}

#[test]
fn other_spellings_roll_the_same_dice() {
    for (written, means, faces) in [
        ("2d%", "2d100", &[40, 100][..]),
        ("d%", "d100", &[7]),
        ("2d% kh1", "2d100kh1", &[40, 100]),
        ("d%!", "d100x", &[100, 3]),
        ("1d6!", "1d6x", &[6, 3]),
        ("1d6!=6", "1d6x=6", &[6, 3]),
        ("1d6!6", "1d6x6", &[6, 3]),
        ("1d6!>4", "1d6x>4", &[4]),
        ("1d10!2=10", "1d10x2=10", &[10, 10, 10]),
        ("2d10!>=9cs>=8", "2d10x>=9cs>=8", &[9, 8, 2]),
        ("1d6!p", "1d6xp", &[6, 3]),
        ("1d6!P>=5", "1d6xp>=5", &[5, 3]),
        ("1d6!!", "1d6xs", &[6, 3]),
        ("1d6!!cs>=8", "1d6xscs>=8", &[6, 3]),
        ("4dF!kh1", "4dFxkh1", &[3, 1, 1, 1, 1]),
    ] {
        let (a, b) = (roll(written, faces), roll(means, faces));
        assert_eq!((a.dice, a.kind), (b.dice, b.kind), "{written}");
    }
}

#[test]
fn totals() {
    for (formula, faces, expected) in [
        // Penetrating: the natural face decides, and 1 comes off each added roll only.
        ("1d6xp", &[6, 6, 3][..], 13.0),
        ("1d6xp", &[6, 1], 6.0),
        ("1d6xp2=6", &[6, 6, 6], 16.0),
        ("1d6xp5xp6", &[5, 6, 2], 11.0),
        ("1d6xpmin2", &[6, 1], 8.0),
        ("1d6r1xp", &[1, 6, 4], 9.0),
        ("2d6xpkh1", &[6, 2, 6, 5], 10.0),
        // Compounding adds up like `x`.
        ("1d6xs", &[6, 3], 9.0),
        ("1d6xs>=5", &[5, 6, 1], 12.0),
        ("1d6xs1=6", &[6, 6], 12.0),
        // Imploding: only the first settled roll, and the roll taken off ends it.
        ("1d10xoi1", &[1, 7], -6.0),
        ("1d10xoi1", &[10, 1], 11.0),
        ("1d10i1", &[1, 1], 0.0),
        ("1d10i", &[1, 7], -6.0),
        ("1d10xi", &[1, 10], -9.0),
        ("1d10i1i2", &[2, 5], -3.0),
        ("1d10r1i1", &[1, 1, 4], -3.0),
        ("1d10r1i1", &[1, 5], 5.0),
        ("1d10i1max5", &[1, 9], -4.0),
        ("2d10i1kl1", &[1, 7, 2], -6.0),
        ("2dFi", &[1, 3, 2], -2.0),
        // One roll can do both: explosions come first.
        ("1d6x1i1", &[1, 4, 5], 0.0),
        ("1d6i1xp1", &[1, 4, 5], -1.0),
        // Listed faces.
        ("2d{0,0,1,1,2,3}", &[3, 6], 4.0),
        ("d{-1, 0, 0, 0, 0, 1}", &[1], -1.0),
        ("1d{1,2,5}x", &[3, 2], 7.0),
        ("1d{5,2,1}i", &[3, 1], -4.0),
        ("3d{2,4,8}dl1min4", &[1, 1, 3], 12.0),
        ("1d{0,2}r0", &[1, 2], 2.0),
        ("2d{3}", &[1, 1], 6.0),
        ("{1d{1,9}, 1d6}kh1 + 1", &[2, 6], 10.0),
    ] {
        assert_eq!(roll(formula, faces).kind, total(expected), "{formula}");
    }
}

#[test]
fn counts() {
    for (formula, faces, expected) in [
        ("1d6xpcs>=6", &[6, 6, 3][..], 1),
        ("1d6xpcs>=5", &[6, 6, 3], 2),
        ("1d6xscs>=8", &[6, 3], 1),
        ("1d6xcs>=8", &[6, 3], 0),
        ("1d6xscs>=3", &[6, 3], 1),
        ("1d6xcs>=3", &[6, 3], 2),
        ("1d6xscs", &[6, 3], 1),
        ("1d6cs xs", &[6, 3], 1),
        ("1d6xsds", &[6, 3], 1),
        ("1d6xscf", &[6, 3], -1),
        ("1d6xscs=6", &[6, 3], 0),
        ("1d6xsodd", &[6, 3], 1),
        ("3d10cs>=7ds10", &[10, 7, 2], 3),
        ("3d10cs>=7ds", &[10, 7, 2], 3),
        ("2d10cs>=7ds10cf=1", &[10, 1], 1),
        ("1d10ds10", &[10], 1),
        ("2d10ds9ds10", &[9, 10], 2),
        ("1d10xcs>=7ds", &[10, 10, 2], 4),
        ("2d10kh1cs>=7ds", &[10, 10], 2),
        ("1d10i1ms2", &[1, 7], -8),
        ("1d10xsi1cs>=0", &[1, 7], 0),
        ("3d{0,0,1,1,2,3}cs", &[1, 5, 6], 1),
        ("3d{0,0,1,1,2,3}cs>=1cf0", &[1, 5, 6], 1),
    ] {
        assert_eq!(roll(formula, faces).kind, successes(expected), "{formula}");
    }
}

#[test]
fn what_036_read_as_two_modifiers_still_does() {
    assert_eq!(roll("2d6xsf=1", &[6, 3, 1]).kind, successes(-1));
    assert_eq!(roll("2d6dsf=1", &[1, 4]).kind, successes(0));
}

#[test]
fn mistakes_are_errors() {
    for formula in [
        "1d6!!!",
        "1d6! !",
        "1d6!!p",
        "1d6! p",
        "1d6!o",
        "1d6xpx",
        "1d6xsx",
        "1d6xpxs",
        "1d6!p!!",
        "1d6xoxp",
        "1d6xoxs",
        "3d10cs>=7i1",
        "1d10i1odd",
        "1d10xi1sf1",
        "1d6ds6ms3",
        "{1d6}ds",
        "{1d6}!",
        "{1d6}i",
        "1d6xp2>",
        "6%",
        "1d%%",
        "!",
        "d{}",
        "d{1.5,2}",
        "d{STAT,2}",
        "d{1+1}",
        "d{1,}",
        "d{1",
        "d{1d6}",
        "d{4294967296}",
        "d{--1}",
    ] {
        parse_error(formula);
    }
    assert_eq!(parse_error("d{1.5,2}"), 2);
    assert_eq!(parse_error("d{1,STAT}"), 4);
}

#[test]
fn a_die_lists_a_limited_number_of_faces() {
    let list = |n: usize| format!("1d{{{}}}", vec!["1"; n].join(","));
    assert!(DiceFormula::parse(&list(MAX_LISTED_FACES)).is_ok());
    parse_error(&list(MAX_LISTED_FACES + 1));
}

#[test]
fn every_extra_roll_counts_to_the_limits() {
    for formula in ["1d{3}x", "1d1xp", "1d1xs", "1d1x100=1i1"] {
        let out = resolve(
            &DiceFormula::parse(formula).unwrap(),
            &PlaceholderBindings::new(),
            &mut seeded(1),
        );
        assert_eq!(out, Err(FormulaError::IterationCapExceeded), "{formula}");
    }
    let out = resolve(
        &DiceFormula::parse("501d1i").unwrap(),
        &PlaceholderBindings::new(),
        &mut seeded(1),
    );
    assert_eq!(out, Err(FormulaError::DiceCountExceeded));
}

#[test]
fn a_roll_keeps_its_faces_and_says_why_each_was_made() {
    let out = roll("1d6r2xp1i1", &[2, 1, 4, 5]);
    let die = &out.dice[0];
    assert_eq!(die.rolls, [2, 1, 4, 5]);
    assert_eq!(
        die.steps,
        [ChainStep::Reroll, ChainStep::Penetrate, ChainStep::Implode]
    );
    assert_eq!(die.counted(), [1, 4, 5]);
    assert_eq!(die.final_value, 1 + 3 - 5);

    let out = roll("1d{0,0,3}", &[3]);
    assert_eq!(out.dice[0].sides, DieSides::Faces(vec![0, 0, 3]));
    let json = serde_json::to_string(&out).unwrap();
    assert!(json.contains(r#""sides":{"Faces":[0,0,3]}"#), "{json}");
}

#[test]
fn stored_rolls_replay_without_drawing() {
    let bindings = PlaceholderBindings::new();
    for (formula, faces) in [
        ("1d6xpcs>=5", &[6, 6, 3][..]),
        ("1d6xscs", &[6, 3]),
        ("1d10xoi1 + 5", &[1, 7]),
        ("3d10cs>=7ds", &[10, 7, 2]),
        ("2d{0,0,1,1,2,3}x", &[3, 6, 1]),
        ("2d%!", &[100, 4, 5]),
    ] {
        let first = roll(formula, faces);
        let json = serde_json::to_string(&first).unwrap();
        let stored: RollResolution = serde_json::from_str(&json).unwrap();
        let same = replay(
            recorded(formula, &bindings, &stored),
            None,
            ReplayEdit::None,
            &mut Faces::new(&[]),
        );
        assert_eq!(same.as_ref(), Ok(&first), "{formula}");
    }
}

#[test]
fn a_reroll_replaces_an_imploded_die() {
    let bindings = PlaceholderBindings::new();
    let first = roll("1d10i1", &[1, 7]);
    let out = replay(
        recorded("1d10i1", &bindings, &first),
        None,
        ReplayEdit::RerollDie(0),
        &mut Faces::new(&[1]),
    )
    .unwrap();
    assert_eq!(out.kind, total(1.0));
    assert_eq!(out.dice[0].rolls, [1, 7, 1]);
}

#[test]
fn a_face_that_is_not_listed_is_refused() {
    let bindings = PlaceholderBindings::new();
    let formula = "1d{0,0,1,1,2,3}";
    let mut stored = roll(formula, &[1]);
    stored.dice[0].rolls = vec![4];
    let refused = |formula, stored: &RollResolution| {
        matches!(
            replay(
                recorded(formula, &bindings, stored),
                None,
                ReplayEdit::None,
                &mut Faces::new(&[]),
            ),
            Err(FormulaError::ReplayMismatch(_))
        )
    };
    assert!(refused(formula, &stored));
    // A die with other faces isn't the same die.
    assert!(refused("1d{0,1,2,3}", &roll(formula, &[1])));
}

#[test]
fn a_breakdown_adds_up() {
    let bindings = PlaceholderBindings::new();
    let out = roll("1d10i1 + 5", &[1, 7]);
    let Some(Breakdown::Sum(parts)) = breakdown("1d10i1 + 5", &out, &bindings) else {
        panic!("a sum");
    };
    assert_eq!(
        parts[0].kind,
        AddendKind::Die {
            index: 0,
            value: -6
        }
    );
    assert_eq!(
        parts[1].kind,
        AddendKind::Constant {
            value: 5.0,
            placeholder: None
        }
    );

    for (formula, faces, marks) in [
        ("2d6xpcs>=6", &[6, 6, 5, 6, 1][..], vec![true, true]),
        ("2d6xpcs>=6xp", &[5, 6, 1], vec![false, true]),
        ("2d6xscs", &[6, 3, 5], vec![true, false]),
        ("3d10cs>=7ds2", &[10, 2, 3], vec![true, true, false]),
        ("2d{0,1,2}cs", &[3, 2], vec![true, false]),
    ] {
        let out = roll(formula, faces);
        assert_eq!(
            breakdown(formula, &out, &bindings),
            Some(Breakdown::Successes(marks)),
            "{formula}"
        );
    }
}

#[test]
fn rewriting_prints_the_letter_spellings() {
    for (formula, printed) in [
        ("2d%!", "2d100x"),
        ("1d6!p2=6 kh1", "1d6xp2=6kh1"),
        ("1d6!!cs", "1d6xs cs"),
        ("d{ -1,0, 0,1 }i!", "1d{-1, 0, 0, 1}i x"),
        ("3d10cs>=7ds", "3d10cs>=7ds"),
        ("1d10xo i1", "1d10xo i1"),
    ] {
        let out = rewrite_dice_terms(formula, |_| Some(TermEdit::default())).unwrap();
        assert_eq!(out, printed);
    }
    let two = rewrite_dice_terms("d{0,1}", |view| {
        assert_eq!(view.sides, None);
        Some(TermEdit {
            count: Some(2),
            add: vec![],
        })
    });
    assert_eq!(two.as_deref(), Ok("2d{0, 1}"));
}

#[test]
fn listed_faces_come_up_evenly() {
    let formula = DiceFormula::parse("1000d{10,20,30,40,50,60}").unwrap();
    let mut seen = [0_u32; 6];
    let mut rng = seeded(37);
    for _ in 0..60 {
        let roll = resolve(&formula, &PlaceholderBindings::new(), &mut rng).unwrap();
        for die in roll.dice {
            seen[usize::try_from(die.final_value / 10 - 1).unwrap()] += 1;
        }
    }
    assert!(
        seen.iter().all(|count| (9_500..=10_500).contains(count)),
        "{seen:?}"
    );
}

#[test]
fn a_repeated_face_is_likelier() {
    let formula = DiceFormula::parse("1000d{-1,0,0,0,0,1}").unwrap();
    let roll = resolve(&formula, &PlaceholderBindings::new(), &mut seeded(37)).unwrap();
    let count = |face| {
        roll.dice
            .iter()
            .filter(|die| die.final_value == face)
            .count()
    };
    assert!((600..=730).contains(&count(0)), "{}", count(0));
    assert!((120..=215).contains(&count(1)), "{}", count(1));
}
