use super::*;
use crate::DiceFormula;
use crate::testing::Cycle;

fn resolve_str(source: &str, values: Vec<u32>) -> Result<RollResolution, FormulaError> {
    let formula = DiceFormula::parse(source)?;
    let mut rng = Cycle::new(values);
    resolve(&formula, &PlaceholderBindings::new(), &mut rng)
}

#[test]
fn arithmetic_4d6_plus_2() {
    // rolls (0-indexed face = value-1): 3,4,2,5 -> faces 4,5,3,6
    let result = resolve_str("4d6+2", vec![3, 4, 2, 5]).unwrap();
    assert_eq!(result.dice.len(), 4);
    assert_eq!(
        result.kind,
        ResolutionKind::Total(4.0 + 5.0 + 3.0 + 6.0 + 2.0)
    );
}

#[test]
fn keep_highest_drops_are_shown_not_hidden() {
    // faces: 6,1,4,2 -> keep highest 3 (6,4,2), drop the 1
    let result = resolve_str("4d6kh3", vec![5, 0, 3, 1]).unwrap();
    assert_eq!(result.dice.len(), 4);
    assert_eq!(result.dice.iter().filter(|d| d.kept).count(), 3);
    let dropped: Vec<_> = result.dice.iter().filter(|d| !d.kept).collect();
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0].final_value, 1);
}

#[test]
fn reroll_shows_multi_entry_rolls_chain() {
    // first die: face 1 (value 1) triggers reroll (r1), reroll -> face 5 (value 5)
    // second die: face 4 (value 4), no reroll
    let result = resolve_str("2d6r1", vec![0, 4, 3]).unwrap();
    let rerolled = result
        .dice
        .iter()
        .find(|d| d.rolls.len() > 1)
        .expect("one die should have rerolled");
    assert_eq!(rerolled.rolls[0], 1);
    assert_eq!(rerolled.final_value, 5);
}

#[test]
fn explode_chain_on_max_face() {
    // d6 exploding on max: face 6 (value 5) -> explode -> face 6 (5) -> explode -> face 2 (1)
    let result = resolve_str("1d6x", vec![5, 5, 1]).unwrap();
    assert_eq!(result.dice.len(), 1);
    assert_eq!(result.dice[0].rolls, vec![6, 6, 2]);
    assert_eq!(result.dice[0].final_value, 14);
}

#[test]
fn success_counting_pool() {
    // 8 d10s, count successes >= 7. faces (value+1): 7,3,8,10,1,7,6,9 -> 5 successes (7,8,10,7,9)
    let faces = vec![6, 2, 7, 9, 0, 6, 5, 8];
    let result = resolve_str("8d10cs>=7", faces).unwrap();
    assert_eq!(result.kind, ResolutionKind::SuccessCount(5));
}

#[test]
fn fate_die_faces_in_range() {
    // face values 0,1,2 map to -1,0,1
    let result = resolve_str("4dF", vec![0, 1, 2, 1]).unwrap();
    assert_eq!(result.dice.len(), 4);
    for die in &result.dice {
        assert!(die.final_value >= -1 && die.final_value <= 1);
        assert_eq!(die.sides, DieSides::Fate);
    }
    assert_eq!(result.kind, ResolutionKind::Total(-1.0 + 0.0 + 1.0 + 0.0));
}

#[test]
fn fate_dice_add_to_a_placeholder() {
    // Draws 0,1,2,1 -> faces -1,0,1,0, plus 3.
    let formula = DiceFormula::parse("4dF + SKILL").unwrap();
    let mut bindings = PlaceholderBindings::new();
    bindings.insert("SKILL".to_string(), 3.0);
    let mut rng = Cycle::new(vec![0, 1, 2, 1]);
    let result = resolve(&formula, &bindings, &mut rng).unwrap();
    assert_eq!(result.dice.len(), 4);
    for die in &result.dice {
        assert!(die.final_value >= -1 && die.final_value <= 1);
        assert_eq!(die.sides, DieSides::Fate);
    }
    assert_eq!(
        result.kind,
        ResolutionKind::Total(-1.0 + 0.0 + 1.0 + 0.0 + 3.0)
    );
}

#[test]
fn nested_dice_size() {
    // (2d4) -> faces 2,3 (values 2,3) sum=5 dice -> 5d8, each rolls face value+1
    let result = resolve_str("(2d4)d8", vec![1, 2, 0, 1, 2, 3, 4]).unwrap();
    // 2 dice for the (2d4) plus 5 dice for the d8 outer roll
    assert_eq!(result.dice.len(), 7);
}

#[test]
fn math_function_floor() {
    // 1d20 face value 9 (index 8) -> floor(9/2) = 4
    let result = resolve_str("floor(1d20/2)", vec![8]).unwrap();
    assert_eq!(result.kind, ResolutionKind::Total(4.0));
}

#[test]
fn malformed_formula_rolls_no_dice() {
    let err = DiceFormula::parse("1d20 +").unwrap_err();
    assert!(matches!(err, FormulaError::ParseError { .. }));
}

#[test]
fn unbounded_explode_condition_is_capped_not_hung() {
    // 1d6x>=1 always matches, forcing the iteration cap to trigger.
    let err = resolve_str("1d6x>=1", vec![0]).unwrap_err();
    assert_eq!(err, FormulaError::IterationCapExceeded);
}

#[test]
fn placeholder_substitution_changes_result_by_exact_delta() {
    let formula = DiceFormula::parse("1d20 + STAT").unwrap();
    let mut bindings_low = PlaceholderBindings::new();
    bindings_low.insert("STAT".to_string(), 3.0);
    let mut rng = Cycle::new(vec![9]);
    let low = resolve(&formula, &bindings_low, &mut rng).unwrap();

    let mut bindings_high = PlaceholderBindings::new();
    bindings_high.insert("STAT".to_string(), 8.0);
    let mut rng = Cycle::new(vec![9]);
    let high = resolve(&formula, &bindings_high, &mut rng).unwrap();

    let ResolutionKind::Total(low_v) = low.kind else {
        panic!("expected Total")
    };
    let ResolutionKind::Total(high_v) = high.kind else {
        panic!("expected Total")
    };
    assert!((high_v - low_v - 5.0).abs() < f64::EPSILON);
}

#[test]
fn missing_placeholder_is_rejected_not_defaulted() {
    let formula = DiceFormula::parse("1d20 + STAT").unwrap();
    let mut rng = Cycle::new(vec![9]);
    let err = resolve(&formula, &PlaceholderBindings::new(), &mut rng).unwrap_err();
    assert_eq!(err, FormulaError::MissingPlaceholder("STAT".to_string()));
}

#[test]
fn formula_without_placeholders_ignores_bindings() {
    let formula = DiceFormula::parse("2d8").unwrap();
    let mut rng_a = Cycle::new(vec![3, 5]);
    let mut bindings = PlaceholderBindings::new();
    bindings.insert("UNUSED".to_string(), 99.0);
    let with_bindings = resolve(&formula, &bindings, &mut rng_a).unwrap();

    let mut rng_b = Cycle::new(vec![3, 5]);
    let without_bindings = resolve(&formula, &PlaceholderBindings::new(), &mut rng_b).unwrap();

    assert_eq!(with_bindings.kind, without_bindings.kind);
}

#[test]
fn keep_explode_and_counting_compose_with_a_placeholder_count() {
    // 4 dice (bound via the `skill` placeholder), keep top 3, explode
    // on 6, count successes at 4+.
    let formula = DiceFormula::parse("(skill)d6kh3x=6cs>=4").unwrap();
    let mut bindings = PlaceholderBindings::new();
    bindings.insert("skill".to_string(), 4.0);

    // die1: raw 5 -> face 6, explodes; explosion raw 2 -> face 3 (stop)
    // die2: raw 3 -> face 4
    // die3: raw 1 -> face 2
    // die4: raw 0 -> face 1
    let mut rng = Cycle::new(vec![5, 2, 3, 1, 0]);
    let result = resolve(&formula, &bindings, &mut rng).unwrap();

    // Exploding a die extends its own `rolls` chain rather than
    // adding a new pool entry, so 4 dice were requested and 4
    // `DieOutcome`s are present overall.
    assert_eq!(result.dice.len(), 4);

    let exploded = result
        .dice
        .iter()
        .find(|d| d.rolls.len() > 1)
        .expect("one die should have exploded");
    assert_eq!(
        exploded.rolls,
        vec![6, 3],
        "full chain (original 6 plus every explosion) must be recorded"
    );
    assert_eq!(exploded.final_value, 9);
    assert!(
        exploded.kept,
        "the exploded die (9) is in the top 3 and should be kept"
    );

    let kept = result.dice.iter().filter(|d| d.kept).count();
    let dropped: Vec<_> = result.dice.iter().filter(|d| !d.kept).collect();
    assert_eq!(kept, 3, "kh3 should keep exactly 3 of the 4 dice");
    assert_eq!(dropped.len(), 1, "kh3 should drop exactly 1 of the 4 dice");
    assert_eq!(
        dropped[0].final_value, 1,
        "the lowest die (face 1) should be the one dropped"
    );

    // Kept rolls are 6 and 3 (die1), 4 (die2) and 2 (die3): 6 and 4 count at cs>=4.
    assert_eq!(result.kind, ResolutionKind::SuccessCount(2));
}

#[test]
fn a_d20_plus_a_placeholder_adds_up() {
    let formula = DiceFormula::parse("1d20+modifier").unwrap();
    let mut bindings = PlaceholderBindings::new();
    bindings.insert("modifier".to_string(), 7.0);

    // raw 14 -> face 15
    let mut rng = Cycle::new(vec![14]);
    let result = resolve(&formula, &bindings, &mut rng).unwrap();

    let ResolutionKind::Total(total) = result.kind else {
        panic!("expected Total")
    };
    assert_eq!(total, 22.0, "1d20(15) + modifier(7) = 22");
    assert_eq!(result.dice.len(), 1);
    assert_eq!(result.dice[0].final_value, 15);
}

#[test]
fn a_lone_die_is_its_own_total() {
    let formula = DiceFormula::parse("1d20").unwrap();
    // raw 16 -> face 17
    let mut rng = Cycle::new(vec![16]);
    let result = resolve(&formula, &PlaceholderBindings::new(), &mut rng).unwrap();

    assert_eq!(result.dice.len(), 1);
    assert_eq!(result.dice[0].final_value, 17);
    assert_eq!(result.kind, ResolutionKind::Total(17.0));
}

#[test]
fn a_placeholder_can_size_a_pool_of_dice() {
    let formula = DiceFormula::parse("(rating)d6kh1").unwrap();
    let mut bindings = PlaceholderBindings::new();
    bindings.insert("rating".to_string(), 3.0);

    // raw 1,4,2 -> faces 2,5,3 -> kh1 keeps the highest (5)
    let mut rng = Cycle::new(vec![1, 4, 2]);
    let result = resolve(&formula, &bindings, &mut rng).unwrap();

    assert_eq!(
        result.dice.len(),
        3,
        "a rating of 3 should roll a pool of 3d6"
    );
    let kept: Vec<_> = result.dice.iter().filter(|d| d.kept).collect();
    assert_eq!(kept.len(), 1, "kh1 should keep exactly one die");
    assert_eq!(kept[0].final_value, 5, "the highest of faces 2,5,3 is 5");
    assert_eq!(result.kind, ResolutionKind::Total(5.0));
}

#[test]
fn two_placeholders_can_size_one_pool_of_dice() {
    let formula = DiceFormula::parse("(attribute+skill)d6cs>=6").unwrap();
    let mut bindings = PlaceholderBindings::new();
    bindings.insert("attribute".to_string(), 2.0);
    bindings.insert("skill".to_string(), 1.0);

    // Pool of 3 (attribute 2 + skill 1) d6. Raw values 5,5,0 -> faces 6,6,1:
    // two sixes (successes), one non-six.
    let mut rng = Cycle::new(vec![5, 5, 0]);
    let result = resolve(&formula, &bindings, &mut rng).unwrap();

    assert_eq!(result.dice.len(), 3);
    assert_eq!(result.kind, ResolutionKind::SuccessCount(2));
}

#[test]
fn adding_two_success_counts_sums_them() {
    let formula = DiceFormula::parse("2d6cs>=6+1d6cs>=6").unwrap();

    // Pool A (2d6): raw 5,0 -> faces 6,1 -> one success.
    // Pool B (1d6): raw 5 -> face 6 -> one success.
    // Combined: 2 successes total, not a plain numeric total of the faces.
    let mut rng = Cycle::new(vec![5, 0, 5]);
    let result = resolve(&formula, &PlaceholderBindings::new(), &mut rng).unwrap();

    assert_eq!(result.dice.len(), 3);
    assert_eq!(
        result.kind,
        ResolutionKind::SuccessCount(2),
        "two separately-thresholded pools added together must sum their success counts, not degrade to a Total"
    );
}

#[test]
fn a_success_count_plus_a_number_stays_a_success_count() {
    let formula = DiceFormula::parse("2d6cs>=6+3").unwrap();

    // 2d6: raw 5,0 -> faces 6,1 -> one success. The number has no successes to add.
    let mut rng = Cycle::new(vec![5, 0]);
    let result = resolve(&formula, &PlaceholderBindings::new(), &mut rng).unwrap();

    assert_eq!(result.kind, ResolutionKind::SuccessCount(1));
}
