use super::{build_app_from, fs, output, stage, Options, Simulator};
use serde_json::json;

#[test]
#[ignore = "delivers a retained Canvas wake and a current native timer in two simulator publications"]
pub(super) fn a_retired_canvas_wake_cannot_fire_the_replacement_timer() -> Result<(), String> {
    let staged = stage(&output(), "canvas-retired-wake", json!({}))?;
    fs::write(
        staged.join("app.contract"),
        include_str!("retired-wake.contract"),
    )
    .map_err(|error| error.to_string())?;
    let mut device = Simulator::named("canvas-retired-wake").map_err(|e| e.to_string())?;
    for development in [true, false] {
        let product = build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "canvas-retired-wake",
            &staged.join("app.contract"),
        )
        .map_err(|e| e.to_string())?;
        device.install(&product).map_err(|e| e.to_string())?;
        for (check, seed) in [
            ("--check-same-deadline-canvas-wake", "control"),
            ("--check-same-deadline-canvas-wake", "--retired-wake-drains"),
            (
                "--check-same-deadline-canvas-wake",
                "--unscoped-canvas-wake",
            ),
            ("--check-retired-canvas-wake", "control"),
            ("--check-retired-canvas-wake", "--retired-wake-drains"),
            (
                "--check-retired-canvas-wake",
                "--keep-canvas-clock-ownership",
            ),
        ] {
            let file = device.documents(&product).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(file.join("canvas-resident.json"));
            let mut args = vec![check];
            if seed != "control" {
                args.push(seed);
            }
            let pid = device.start(&product, &args).map_err(|e| e.to_string())?;
            let row = device.tree(&product, "canvas-resident.json", pid);
            device.stop(pid).map_err(|e| e.to_string())?;
            let row = row.map_err(|e| e.to_string())?;
            eprintln!("development={development}, check={check}, seed={seed}: {row}");
            if seed == "--keep-canvas-clock-ownership" {
                assert_eq!(
                    row["error"]["message"], "disposing Canvas kept the previous session's clock",
                    "{row}"
                );
            } else if seed == "--unscoped-canvas-wake" {
                assert_eq!(
                    row["error"]["message"],
                    "the retired Canvas wake posted a clock interval at the same deadline",
                    "{row}"
                );
                check_firing(&row["staleWake"]);
            } else {
                assert!(row["error"].is_null(), "{row}");
                assert_eq!(
                    row["staleWake"],
                    json!({"intervals": 0, "clockTurns": 0, "fired": false})
                );
                check_firing(&row["currentWake"]);
            }
        }
    }
    device.delete().map_err(|e| e.to_string())
}

fn check_firing(row: &serde_json::Value) {
    assert_eq!(row["intervals"], 1, "{row}");
    assert_eq!(row["fired"], true, "{row}");
    assert!(matches!(row["clockTurns"].as_u64(), Some(1 | 2)), "{row}");
}
