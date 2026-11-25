//! No game links the bake (LLP 1183.006 B4): the only crate of the workspace that
//! depends on it through a normal edge is the tool that runs it, the scene
//! checker, which no game links (its own `tests/linked.rs`).

use std::process::Command;

/// The crates `cargo tree --invert` names as depending on the bake through
/// normal edges, other than the scene checker.
fn dependents(tree: &str) -> Vec<&str> {
    let lines = tree
        .lines()
        .filter(|l| !l.starts_with('0') && !l.trim().is_empty());
    let lines = lines.map(|l| l.trim_start_matches(|c: char| c.is_ascii_digit()));
    lines
        .filter(|l| !l.starts_with("exact-game-scene-text "))
        .collect()
}

#[test]
fn no_crate_but_the_tool_depends_on_the_bake() {
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/../Cargo.toml");
    let out = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--offline",
            "-q",
            "-e",
            "normal",
            "--prefix",
            "depth",
        ])
        .args(["--manifest-path", manifest, "-i", "exact-game-asset-bake"])
        .output()
        .expect("cargo runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let tree = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(tree.starts_with("0exact-game-asset-bake "), "{tree}");
    assert!(tree.contains("1exact-game-scene-text "), "{tree}");
    assert_eq!(dependents(&tree), Vec::<&str>::new());
}

#[test]
fn seeded_a_game_that_depends_on_it_is_refused() {
    let tree =
        "0exact-game-asset-bake v0.1.0\n1exact-game-scene-text v0.1.0\n1exact-game-belfry v0.1.0\n";
    assert_eq!(dependents(tree), ["exact-game-belfry v0.1.0"]);
}
