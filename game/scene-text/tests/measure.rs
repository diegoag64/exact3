//! LLP 1183.004 K15's bars for the checker's own share, read natively: 50 ms for
//! Lantern Field's file and 150 ms for a generated scene of 10,000 entities, each
//! a lantern prefab instance. Run with `--release -- --ignored --nocapture`.

mod common;

use std::time::{Duration, Instant};

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

fn time(files: &[(String, String)], desc: &exact_game_scene_text::Desc) -> Duration {
    let runs = (0..21).map(|_| {
        let start = Instant::now();
        let v = exact_game_scene_text::check(desc, files);
        let took = start.elapsed();
        assert!(v.diagnostics.is_empty(), "{}", v.report());
        took
    });
    median(runs.collect())
}

/// Lantern Field's prefabs, and a scene of `n` lanterns on a grid.
fn generated(n: usize) -> String {
    let field = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/lantern-field/content/field.scene"
    ))
    .unwrap();
    let prefabs = &field[..field.find("scene field").unwrap()];
    let mut text = format!("{prefabs}scene many\n");
    for i in 0..n {
        let (x, y) = (i % 100, i / 100);
        text.push_str(&format!(
            "  use lantern lantern.{i} {{ at: ({x}.5, -{y}.25, 0) }}\n"
        ));
    }
    text
}

#[test]
#[ignore]
fn checker_bars() {
    let desc = common::lantern_field();
    let started = Instant::now();
    use exact_game_lantern_field::{authored::Authored, LanternField};
    let d = exact_game_core::authoring::describe::<LanternField, Authored>().expect("eligible");
    let bytes = d.export();
    let exported = started.elapsed();
    let read = median(
        (0..21)
            .map(|_| {
                let start = Instant::now();
                exact_game_scene_text::Desc::read(&bytes).unwrap();
                start.elapsed()
            })
            .collect(),
    );
    let field = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/lantern-field/content/field.scene"
    ))
    .unwrap();
    let lf = time(&[("field.scene".into(), field)], &desc);
    let many = generated(10_000);
    let big = time(&[("many.scene".into(), many.clone())], &desc);
    let small = time(&[("many.scene".into(), generated(1_250))], &desc);
    println!(
        "description: {} bytes, exported in {exported:?}, read in {read:?}",
        bytes.len()
    );
    println!("Lantern Field's file: {lf:?} (bar 50 ms)");
    println!(
        "10,000 entities ({} bytes): {big:?} (bar 150 ms); 1,250: {small:?}",
        many.len()
    );
    assert!(lf < Duration::from_millis(50) && big < Duration::from_millis(150));
}
