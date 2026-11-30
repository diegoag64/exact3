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

#[test]
fn non_finite_values_in_pos_quat_and_scalar_are_refused() {
    for bad in ["NaN", "-NaN", "inf", "-inf"] {
        assert!(
            compare("pos p 1 2 3\n", &format!("pos p {bad} 2 3\n")).is_err(),
            "accepted pos with {bad}"
        );
        assert!(
            compare("pos p 1 2 3\n", &format!("pos p {bad} {bad} {bad}\n")).is_err(),
            "accepted all-{bad} pos"
        );
        assert!(
            compare("quat q 0 0 0 1\n", &format!("quat q {bad} 0 0 1\n")).is_err(),
            "accepted quat with {bad}"
        );
        assert!(
            compare(
                "quat q 0 0 0 1\n",
                &format!("quat q {bad} {bad} {bad} {bad}\n")
            )
            .is_err(),
            "accepted all-{bad} quat"
        );
        assert!(
            compare("scalar s 1\n", &format!("scalar s {bad}\n")).is_err(),
            "accepted scalar with {bad}"
        );
        assert!(
            compare(&format!("pos p {bad} 2 3\n"), &format!("pos p {bad} 2 3\n")).is_err(),
            "accepted identical {bad} pos"
        );
        assert!(
            compare(
                &format!("quat q {bad} 0 0 1\n"),
                &format!("quat q {bad} 0 0 1\n")
            )
            .is_err(),
            "accepted identical {bad} quat"
        );
    }
}

#[test]
fn report_refuses_nan_agreement_and_propagates_nan_count_law_maximums() {
    use exact_game_compare::report::report;
    let unique = std::process::id();
    let dir = std::env::temp_dir().join(format!("exact-compare-nan-{unique}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let clean = cubes(CubesArgs {
        n: 1_000,
        seeded: cubes::Seeded::None,
    });
    let mutated = clean
        .lines()
        .map(|line| {
            if line.starts_with("pos camera ") {
                "pos camera NaN NaN NaN"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(dir.join("agree-exact2-cubes-1000.txt"), &mutated).unwrap();
    assert!(
        report(&dir).is_err(),
        "report accepted NaN in agree-exact2-cubes-1000.txt"
    );

    std::fs::write(dir.join("agree-exact2-cubes-1000.txt"), &clean).unwrap();
    // Missing second (max) column makes count-law maximums NaN; report must show NaN, not 0.
    let single_col = "count:rows_written 10\ncount:rows_propagated 5\n";
    std::fs::write(dir.join("count-forest-1000-day.txt"), single_col).unwrap();
    std::fs::write(dir.join("count-forest-5000-day.txt"), single_col).unwrap();
    let (_, verdicts) = report(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let law = verdicts
        .iter()
        .find(|v| v.margin.contains("forest count law, day"))
        .expect("forest count law verdict");
    assert!(!law.met, "NaN max must not satisfy count law");
    assert!(
        law.reading.contains("largest NaN / NaN"),
        "expected largest NaN / NaN, got: {}",
        law.reading
    );
}
