//! The ports do the same work as exact2's own simulations: after the fixed script,
//! exact3's rotations and positions agree with what exact2 printed (the fixtures,
//! from exact2 at e6aba39dd through `exact2/main.rs`), and a port broken on purpose
//! is refused. The comparison's own cases: a quaternion of the other sign is the
//! same rotation; a value moved past its tolerance, or missing, is refused.

use exact_game_compare::agree::{compare, cubes, forest, POSITION};
use exact_game_compare::cubes::{self, CubesArgs};
use exact_game_compare::forest::{Options, Seeded};

const CUBES: &str = include_str!("../fixtures/exact2-cubes-216.txt");
const FOREST: &str = include_str!("../fixtures/exact2-forest-1000.txt");

fn cubes_with(seeded: cubes::Seeded) -> String {
    cubes(CubesArgs { n: 216, seeded })
}

fn forest_with(seeded: Seeded) -> String {
    forest(Options {
        trees: 1000,
        seeded,
        ..Options::default()
    })
}

#[test]
fn the_cubes_turn_as_exact2_turns_them() {
    let agreement = compare(CUBES, &cubes_with(cubes::Seeded::None)).unwrap();
    assert_eq!(agreement.compared, 217 * 4 + 3);
}

#[test]
fn the_forest_moves_as_exact2_moves_it() {
    let agreement = compare(FOREST, &forest_with(Seeded::None)).unwrap();
    assert_eq!(agreement.compared, 16 * 3 + 8);
}

#[test]
fn seeded_cubes_at_one_rate_are_refused() {
    let refusal = compare(CUBES, &cubes_with(cubes::Seeded::OneRate)).unwrap_err();
    eprintln!("refused: {refusal}");
    assert!(refusal.contains("quat cube"), "{refusal}");
}

#[test]
fn seeded_wolves_without_jitter_are_refused() {
    let refusal = compare(FOREST, &forest_with(Seeded::Jitter)).unwrap_err();
    eprintln!("refused: {refusal}");
    assert!(refusal.contains("wolf"), "{refusal}");
}

#[test]
fn a_quaternion_of_the_other_sign_is_the_same_rotation() {
    let a = "quat q 0.5 -0.5 0.5 -0.5\n";
    assert!(compare(a, "quat q -0.5 0.5 -0.5 0.5\n").is_ok());
}

#[test]
fn a_position_past_its_tolerance_is_refused() {
    let moved = format!("pos p 1 2 {}\n", 3.0 + 2.0 * POSITION);
    assert!(compare("pos p 1 2 3\n", "pos p 1 2 3\n").is_ok());
    assert!(compare("pos p 1 2 3\n", &moved).is_err());
}

#[test]
fn a_value_one_side_lacks_is_refused() {
    let refusal = compare("pos p 1 2 3\npos q 0 0 0\n", "pos p 1 2 3\n").unwrap_err();
    assert!(refusal.contains("pos q"), "{refusal}");
    assert!(compare("", "").is_err(), "nothing compared is no agreement");
}
