//! A window's picture is the picture. One held script, run in a window and with
//! none, writes the same screenshot, report and hash; and in the window the frame
//! read back is one whose present was shown, and the window's own texture after
//! the blit holds the same pixels (the run refuses otherwise). These open windows,
//! so they are ignored by default:
//! `cargo test -p exact-game-native --test window -- --ignored`.
mod common;

use common::*;

type Check = Result<(), String>;

const SCRIPT: &str = "0 draw 0.5
10 key KeyD down
20 pointer 100 80 down
22 pointer 100 80 up
25 key KeyD up
30 size 400x300 1
30 draw 0.25
40 size 400x300 2
45 draw 0.75
";

/// A held run of `game` over the script, in a window or not: what it printed,
/// its screenshot and its report.
fn held_run(game: &str, window: bool, seed: Option<&str>) -> Result<[Vec<u8>; 3], String> {
    let name = format!("{game}-{window}-{seed:?}");
    let input = scratch(&format!("{name}.txt"));
    let (png, json) = (
        scratch(&format!("{name}.png")),
        scratch(&format!("{name}.json")),
    );
    std::fs::write(&input, SCRIPT).unwrap();
    let mut command = std::process::Command::new(example(game));
    command.args(["--held", "--ticks", "60", "--hash", "--input"]);
    command
        .arg(&input)
        .arg("--screenshot")
        .arg(&png)
        .arg("--report")
        .arg(&json);
    if window {
        command.arg("--window");
    }
    if let Some(seed) = seed {
        command.args(["--seed", seed]);
    }
    let out = command.output().unwrap();
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let read = |path| std::fs::read(path).unwrap();
    Ok([out.stdout, read(&png), read(&json)])
}

/// The window's run, seeded or not, against the same script with no window.
fn same_picture(game: &str, seed: Option<&str>) -> Check {
    let none = held_run(game, false, None)?;
    let window = held_run(game, true, seed)?;
    for (at, what) in ["hashes", "screenshots", "reports"].into_iter().enumerate() {
        if none[at] != window[at] {
            return Err(format!(
                "{game}: the {what} with a window and with none differ"
            ));
        }
    }
    eprintln!(
        "{game}: hash {} and {}-byte screenshot equal with a window and with none",
        String::from_utf8_lossy(&none[0]).trim(),
        none[1].len()
    );
    Ok(())
}

#[test]
#[ignore = "opens a window"]
fn a_held_script_in_a_window_draws_the_picture_it_draws_with_none() {
    for game in ["drift", "lantern-field"] {
        same_picture(game, None).unwrap();
    }
}

#[cfg(debug_assertions)]
fn refused(check: Check, why: &str) {
    let error = check.expect_err("the seeded failure was not refused");
    assert!(error.contains(why), "refused for another reason: {error}");
}

#[cfg(debug_assertions)]
#[test]
#[ignore = "opens a window"]
fn seeded_a_window_run_drawn_at_the_wall_clocks_phase_is_refused() {
    refused(same_picture("drift", Some("WallPhase")), "differ");
}

#[cfg(debug_assertions)]
#[test]
#[ignore = "opens a window"]
fn seeded_a_blit_that_transposes_the_picture_is_refused() {
    refused(
        same_picture("drift", Some("BlitTransposed")),
        "the window's texture is not the picture",
    );
}
