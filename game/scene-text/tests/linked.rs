//! Nothing under `game/` that a game links may depend on the checker (LLP
//! 1183.004 K18): no crate of the workspace depends on it through a normal edge,
//! so neither a page nor a native game links it. A tool that needs it takes it as
//! a development dependency.

use std::process::Command;

/// The crates `cargo tree --invert` names as depending on the checker through
/// normal edges, from its output with depth prefixes.
fn dependents(tree: &str) -> Vec<&str> {
    let lines = tree
        .lines()
        .filter(|l| !l.starts_with('0') && !l.trim().is_empty());
    lines
        .map(|l| l.trim_start_matches(|c: char| c.is_ascii_digit()))
        .collect()
}

#[test]
fn no_crate_depends_on_the_checker() {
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
        .args(["--manifest-path", manifest, "-i", "exact-game-scene-text"])
        .output()
        .expect("cargo runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let tree = String::from_utf8(out.stdout).expect("UTF-8");
    assert!(tree.starts_with("0exact-game-scene-text "), "{tree}");
    assert_eq!(dependents(&tree), Vec::<&str>::new());
}

#[test]
fn seeded_a_crate_that_depends_on_it_is_refused() {
    let tree = "0exact-game-scene-text v0.1.0 (game/scene-text)\n1exact-game-lantern-field v0.1.0 (game/fixtures/lantern-field)\n";
    assert_eq!(
        dependents(tree),
        ["exact-game-lantern-field v0.1.0 (game/fixtures/lantern-field)"]
    );
}
