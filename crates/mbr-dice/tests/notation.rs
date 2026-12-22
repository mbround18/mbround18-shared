//! What each piece of notation means, on scripted dice.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod common;

use common::{roll, successes, total};
use mbr_dice::{Breakdown, DiceFormula, FormulaError, PlaceholderBindings, breakdown, resolve};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;

#[test]
fn an_explosion_adds_and_the_breakdown_agrees() {
    let out = roll("1d6x", &[6, 3]);
    assert_eq!(out.kind, total(9.0));
    assert_eq!(out.dice[0].final_value, 9);
    let Some(Breakdown::Sum(parts)) = breakdown("1d6x", &out, &PlaceholderBindings::new()) else {
        panic!("a sum");
    };
    assert_eq!(parts.len(), 1);
    assert!(format!("{parts:?}").contains("value: 9"));
}

#[test]
fn totals() {
    for (formula, faces, expected) in [
        // Rerolls replace, explosions add, and only the last reroll's chain counts.
        ("1d6r1", &[1, 4][..], 4.0),
        ("1d6r1x", &[1, 6, 3], 9.0),
        ("1d6r1", &[1, 1], 1.0),
        ("1d6rr1", &[1, 1, 4], 4.0),
        ("1d6r1r2", &[2, 5], 5.0),
        ("1d1r1", &[1, 1], 1.0),
        // Clamps come before keep and drop, and act on each roll that counts.
        ("2d6min3kl1", &[1, 2], 3.0),
        ("1d6xmax4", &[6, 5], 8.0),
        ("2d6min2max3", &[1, 6], 5.0),
        // An exploded die is ranked by its whole chain.
        ("2d6xkh1", &[6, 1, 5], 7.0),
        // Each keep or drop acts on what the last one left.
        ("4d6kh3kl1", &[1, 2, 5, 6], 2.0),
        ("4d6dh1dl1", &[1, 2, 5, 6], 7.0),
        // Shorthand.
        ("3d10k", &[2, 9, 4], 9.0),
        ("4d6k3", &[1, 2, 5, 6], 13.0),
        ("3d10kh", &[2, 9, 4], 9.0),
        ("3d10kl", &[2, 9, 4], 2.0),
        ("4d10d2", &[1, 2, 5, 6], 11.0),
        ("3d6d", &[1, 2, 3], 5.0),
        ("3d6dh", &[1, 2, 3], 3.0),
        ("2d20KH + 2", &[4, 15], 17.0),
        ("4d6kh9", &[1, 1, 1, 1], 4.0),
        ("4d6d9", &[1, 1, 1, 1], 0.0),
        // Explosions, with and without a limit.
        ("2d10x10", &[10, 10, 3, 4], 27.0),
        ("2d10xo10", &[10, 10, 4], 24.0),
        ("1d10x2=10", &[10, 10, 10], 30.0),
        ("1d10x5=10", &[10, 10, 3], 23.0),
        ("1d10x2>=9", &[9, 10, 10], 29.0),
        ("1d10x0=10", &[10], 10.0),
        ("1d1x3=1", &[1, 1, 1, 1], 4.0),
        ("1d6x5x6", &[5, 6, 1], 12.0),
        // Fate and coins: the script's 1 is the lowest face.
        ("4df", &[1, 2, 3, 3], 1.0),
        ("4dFkh2", &[1, 2, 3, 3], 2.0),
        ("2dFr=-1", &[1, 3, 2], 1.0),
        ("3dc", &[1, 2, 2], 2.0),
        ("0d6", &[], 0.0),
        ("(1d4)d6", &[2, 3, 4], 7.0),
        ("{1d6, 1d8}kh1 + 1", &[4, 7], 8.0),
        ("{1d6, 1d8, 1d10}dl1kl1", &[4, 7, 9], 7.0),
    ] {
        assert_eq!(roll(formula, faces).kind, total(expected), "{formula}");
    }
}

#[test]
fn counts() {
    for (formula, faces, expected) in [
        ("3d6even", &[2, 3, 4][..], 2),
        ("3d6odd", &[2, 3, 4], 1),
        ("3d6eo", &[2, 3, 4], 2),
        ("5d10cs>=6df=1", &[6, 10, 1, 5, 1], 0),
        ("5d10cs>=6cf=1", &[6, 10, 1, 5, 1], 0),
        ("3dcc1", &[1, 2, 2], 2),
        ("3dcc0", &[1, 2, 2], 1),
        ("4dccs=1", &[1, 2, 2, 2], 3),
        ("3d6cs5cs6", &[4, 5, 6], 2),
        ("3d6cs6odd", &[4, 5, 6], 2),
        ("2d6cf1", &[1, 4], -1),
        ("3d6cs>=5sf=1", &[5, 6, 1], 1),
        ("3d6ms10", &[4, 4, 4], 2),
        ("1d6ms-3", &[2], 5),
        // Every roll that counts is tested, so an exploded die can score twice.
        ("1d6xcs>=3", &[6, 3], 2),
        ("1d6x6cs>=3", &[6, 3], 2),
        ("1d10xo<8x10cs>=8", &[2, 10, 9], 2),
        ("1d6r1cs1", &[1, 1], 1),
        ("2d6min3cs3", &[1, 5], 1),
        ("2d6kh1cs>=1", &[1, 5], 1),
        ("2d6cs6 + 2d6cs6", &[6, 6, 6, 1], 3),
    ] {
        assert_eq!(roll(formula, faces).kind, successes(expected), "{formula}");
    }
}

#[test]
fn spacing_and_case_do_not_matter() {
    let tight = roll("1d6r1xcs>=3", &[1, 6, 3]).kind;
    assert_eq!(roll(" 1D6 R 1 X CS >= 3 ", &[1, 6, 3]).kind, tight);
}

#[test]
fn a_success_mark_is_per_die() {
    let out = roll("3d6xcs>=5", &[6, 5, 2, 5]);
    assert_eq!(out.kind, successes(3));
    assert_eq!(
        breakdown("3d6xcs>=5", &out, &PlaceholderBindings::new()),
        Some(Breakdown::Successes(vec![true, false, true]))
    );
}

#[test]
fn the_guides_common_shapes_roll() {
    let guide = include_str!("../../../docs/guides/dice.md");
    let section = guide.split("### Common shapes").nth(1).unwrap();
    let section = section.split("\n## ").next().unwrap();
    let bindings = ["POOL", "BONUS", "SKILL", "DC"].map(|name| (name.to_string(), 3.0));
    let formulas: Vec<_> = section
        .lines()
        .filter_map(|line| line.rsplit_once(" | `")?.1.strip_suffix("` |"))
        .collect();
    assert_eq!(formulas.len(), 19);
    for formula in formulas {
        let parsed = DiceFormula::parse(formula).unwrap();
        let mut rng = ChaCha20Rng::seed_from_u64(1);
        resolve(&parsed, &bindings.clone().into(), &mut rng).unwrap();
    }
}

#[test]
fn nothing_written_is_ignored() {
    for formula in [
        "",
        "1d20 +",
        "1d20 STAT",
        "1d6q",
        "1d6khq",
        "1d6kh1.5",
        "1d6r1.5",
        "1d6min",
        "1d6kh4294967296",
        "1d6cs>=99999999999",
        "3dcc",
        "3dcc2",
        "1d6ms3cs6",
        "1d6ms3ms4",
        "{1d6, 1d8}cs>=3",
        "{1d6, 1d8}x",
        "{1d6",
        "1d",
        "1d6 @ 2",
    ] {
        let parsed = DiceFormula::parse(formula);
        assert!(
            matches!(parsed, Err(FormulaError::ParseError { .. })),
            "{formula}: {parsed:?}"
        );
    }
}
