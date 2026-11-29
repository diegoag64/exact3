//! The garden comparison's state agreement is exact and representation-free.
//! Its retained seeds change one quantity or omit it, and the same comparison
//! that accepts equal output refuses both.

use exact_game_compare::garden::{compare, growth_peak};

const STATE: &str = "\
garden:size 10
garden:day 2
garden:day_tick 17
garden:weather 1
garden:weather_changes 4
garden:market_restocks 4
garden:coins 20
garden:plants:0:0 8
garden:plants:1:2 3
garden:fruit:1:0 2
garden:fruit:1:1 1
";

#[test]
fn equal_integer_state_agrees_quantity_by_quantity() {
    let agreement = compare(STATE, STATE).unwrap();
    assert_eq!(agreement.compared, 9);
}

#[test]
fn seeded_changed_stage_is_refused() {
    let changed = STATE.replace("garden:plants:1:2 3", "garden:plants:1:2 2");
    let refusal = compare(STATE, &changed).unwrap_err();
    eprintln!("refused: {refusal}");
    assert!(refusal.contains("garden:plants:1:2"), "{refusal}");
}

#[test]
fn draw_dependent_weather_is_left_out_of_agreement() {
    let different = STATE
        .replace("garden:weather 1", "garden:weather 3")
        .replace("garden:weather_changes 4", "garden:weather_changes 9");
    assert_eq!(compare(STATE, &different).unwrap().compared, 9);
}

#[test]
fn seeded_every_non_draw_difference_is_reported() {
    let different = STATE
        .replace("garden:coins 20", "garden:coins 19")
        .replace("garden:plants:1:2 3", "garden:plants:1:2 2")
        .replace("garden:fruit:1:1 1\n", "");
    let refusal = compare(STATE, &different).unwrap_err();
    eprintln!("refused: {refusal}");
    assert!(refusal.contains("garden:coins"), "{refusal}");
    assert!(refusal.contains("garden:plants:1:2"), "{refusal}");
    assert!(refusal.contains("garden:fruit:1:1"), "{refusal}");
}

#[test]
fn peak_growth_tick_counts_every_stage_deadline() {
    assert_eq!(growth_peak(100), (2_700, 28));
    assert_eq!(growth_peak(1_000), (2_700, 287));
}
