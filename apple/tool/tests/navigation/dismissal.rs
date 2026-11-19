use super::*;

fn dialog_events(state: &Value) -> &str {
    state["labels"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|label| label["text"].as_str())
        .find(|text| text.starts_with("Closes: "))
        .unwrap()
}

#[test]
#[ignore = "resizes with a pending UIKit dismissal and a retiring visit dialog"]
fn retirement_preserves_pending_dismissal() -> Result<()> {
    prepare_native()?;
    let mut device = Simulator::named(&format!("phase-dismissal-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        let mut failures = Vec::new();
        for (count, development) in [(8, true), (64, true), (8, false), (64, false)] {
            let mut fixture = include_str!("visit_dialog.contract").to_owned();
            for index in 3..count {
                fixture.push_str(&format!(
                    "      dialog id=\"retained-{index}\" width=320 height=280\n        text \"Retained\"\n"
                ));
            }
            let source = source_with(&fixture, "pending-dismissal", "", false, false);
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                "phase-pending-dismissal",
                &source,
            )?;
            let steps = [
                json!({"press":"Open visit sheet"}),
                json!({"show-dialog":"Session sheet"}),
                json!({"dismiss-sheet":"retire"}),
                json!({"show-dialog":"Session sheet"}),
                json!({"dismiss-sheet":"again"}),
            ];
            let seeds = if development {
                &[
                    "",
                    "dialog-clobbers-pending-dismissal",
                    "dialog-repeats-retirement-post",
                ][..]
            } else {
                &[""][..]
            };
            for &seed in seeds {
                let record = walk_capturing(&mut device, &product, "/", &steps, seed, |_| false)?;
                let states = record["walk"].as_array().unwrap();
                let (pending, first, second) = (&states[2], &states[3], &states[5]);
                let first_events = dialog_events(first);
                let second_events = dialog_events(second);
                let setup = pending["modalDepth"] == 2
                    && pending["dialogCoverage"].as_array().map(Vec::len) == Some(count)
                    && pending["dismissalPosted"] == 1
                    && pending["visitRetired"] == true
                    && pending["dismissalResized"] == true;
                // One presented visit retires. It may be deferred once and posted once
                // across the whole walk, independent of the number of retained dialogs.
                let work = ["dialog-retirement-deferred", "dialog-retirement-post"].map(|key| {
                    states
                        .iter()
                        .map(|s| s["work"][key].as_u64().unwrap_or(0))
                        .sum::<u64>()
                });
                eprintln!(
                    "{count} dialogs development={development} seed={seed:?}: setup={setup}, resize decision {}, pending {}, second request {}, events {first_events:?}, {second_events:?}, deferred/posts {work:?}, ms {}",
                    pending["decisionAtResize"], first["dismissalPending"], states[4]["dismissalPosted"],
                    first["milliseconds"],
                );
                let correct = match seed {
                    "dialog-clobbers-pending-dismissal" => {
                        pending["decisionAtResize"] == 0
                            && first["dismissalPending"] == true
                            && states[4]["dismissalPosted"] == 0
                            && first_events == "Closes: 1, 0, 0, cancels: 1"
                    }
                    "dialog-repeats-retirement-post" => {
                        pending["decisionAtResize"] == 1 && work == [1, 2]
                    }
                    _ => {
                        pending["decisionAtResize"] == 1
                            && first["modalDepth"] == 0
                            && first["dismissalPending"] == false
                            && first_events == "Closes: 1, 0, 1, cancels: 1"
                            && states[4]["modalDepth"] == 1
                            && states[4]["dismissalPosted"] == 2
                            && second["modalDepth"] == 0
                            && second["dismissalPending"] == false
                            && second_events == "Closes: 1, 0, 2, cancels: 2"
                            && (!development || work == [1, 1])
                    }
                };
                if !setup || !correct {
                    failures.push(format!(
                        "{count} dialogs development={development} seed={seed:?}: {record}"
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}
