use super::*;

#[test]
#[ignore = "counts settled marked edits on a UIKit editor"]
fn marked_field_edits_retire_when_their_posts_drain() -> Result<()> {
    prepare_native()?;
    let mut device = Simulator::named(&format!("marked-edits-{}", std::process::id()))?;
    marked_edit_walks(&mut device)?;
    device.delete()
}

pub(super) fn marked_edit_walks(device: &mut Simulator) -> Result<()> {
    let source = source_with(
        include_str!("field_lifetime.contract"),
        "marked-edits",
        "",
        false,
        false,
    );
    let mut findings = Vec::new();
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "phase-field-lifetime",
            &source,
        )?;
        for edits in [25, 200] {
            let mut steps: Vec<_> = (1..=edits)
                .map(|edit| json!({"compose-undelivered": format!("Candidate {edit}"), "deliver-marked": "yes"}))
                .collect();
            steps.extend([json!({"press": "Assign"}), json!({"unmark": "yes"})]);
            let seed = "field-retains-settled-marked-edits";
            let variants: &[&str] = if development && edits == 200 {
                &["", seed]
            } else {
                &[""]
            };
            for &variant in variants {
                let record = walk_capturing(device, &product, "/", &steps, variant, |_| false)?;
                let states = record["walk"].as_array().unwrap();
                for (step, state) in states[1..=edits].iter().enumerate() {
                    assert_eq!(state["edit"]["text"], format!("Candidate {}", step + 1));
                    assert_eq!(state["edit"]["marked"], true, "edit {}", step + 1);
                    assert!(shown_label(state, "Model:"), "edit {}", step + 1);
                    if development {
                        assert_eq!(state["work"]["input-turn"], 1, "edit {}", step + 1);
                        for (count, limit) in [("field-settle", 1), ("publication-attempt", 4)] {
                            let work = state["work"][count].as_u64().unwrap_or(0);
                            assert!(work <= limit, "edit {}: {count} is {work}", step + 1);
                        }
                    }
                }
                let assignment = &states[edits + 1];
                assert_eq!(assignment["edit"]["text"], format!("Candidate {edits}"));
                assert_eq!(assignment["edit"]["marked"], true);
                assert!(shown_label(assignment, "Model: Assigned"));
                assert_eq!(states[edits + 2]["edit"]["text"], "Assigned");
                assert_eq!(states[edits + 2]["edit"]["marked"], false);
                if development {
                    let pending = assignment["work"]["field-echo-comparison"]
                        .as_u64()
                        .unwrap_or(0);
                    let elapsed: f64 = states[1..=edits]
                        .iter()
                        .map(|state| state["milliseconds"].as_f64().unwrap())
                        .sum();
                    eprintln!("{edits} marked edits seed={variant:?}: {pending} retained texts, {elapsed:.2} ms");
                    if variant.is_empty() && pending != 0 {
                        findings.push(format!(
                            "{edits} marked edits retained {pending} settled texts"
                        ));
                    } else if variant == seed {
                        assert_eq!(
                            pending, edits as u64,
                            "the seed must retain every settled text"
                        );
                    }
                }
            }
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    Ok(())
}

pub(super) fn field_refocus_keeps_a_newer_edit(device: &mut Simulator) -> Result<()> {
    let source = echo_source(1);
    let mut steps = stalled_echo();
    steps[1]["refocus-before-answer"] = json!("yes");
    let mut findings = Vec::new();
    for development in [true, false] {
        let product = echo_product(&source, development)?;
        let seeds: &[&str] = if development {
            &["", "field-forgets-pending-on-blur"]
        } else {
            &[""]
        };
        for seed in seeds {
            let record = walk_capturing(device, &product, "/", &steps, seed, |_| false)?;
            let states = record["walk"].as_array().unwrap();
            assert_eq!(states[1]["postedBeforeEcho"], 1, "{record}");
            assert_eq!(states[1]["beforeEcho"], "jac", "{record}");
            assert_eq!(states[2]["edit"]["focused"], true, "{record}");
            assert!(shown_label(&states[2], "Model: ja"), "{record}");
            let after = &states[2]["edit"]["text"];
            let writes = &states[2]["fieldWrites"];
            let final_text = &states[5]["edit"]["text"];
            eprintln!("development={development} seed={seed:?}: after={after} writes={writes} final={final_text}");
            if seed.is_empty() {
                if after != "jac"
                    || writes != 0
                    || final_text != "jacket"
                    || !shown_label(&states[5], "Model: jacket")
                {
                    findings.push(format!(
                        "development={development}: a refocused editor lost newer typing"
                    ));
                }
            } else {
                assert_eq!(after, "ja", "{record}");
                assert_eq!(writes, 1, "{record}");
                assert_eq!(final_text, "jaket", "{record}");
                assert!(shown_label(&states[5], "Model: jaket"), "{record}");
            }
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    Ok(())
}

pub(super) fn field_echo_keeps_program_writes_and_lifetime(device: &mut Simulator) -> Result<()> {
    let source = source_with(
        include_str!("field_lifetime.contract"),
        "field-lifetime",
        "",
        false,
        false,
    );
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "phase-field-lifetime",
            &source,
        )?;
        let steps = [
            json!({"probe-field-writes":"yes", "edit":"mixed"}),
            json!({"append-text":"x"}),
            json!({"press":"Submit"}),
            json!({"press":"Assign"}),
            json!({"press":"Submit"}),
            json!({"append-text":"j"}),
            json!({"append-text":"a", "type-before-answer":"c", "blur-before-answer":"yes"}),
            json!({"append-text":"k"}),
            json!({"press":"Submit"}),
            json!({"append-text":"j"}),
            json!({"append-text":"a", "type-before-answer":"c", "leave-before-answer":"/away"}),
            json!({"open":"/"}),
            json!({"edit":"After remount"}),
            json!({"edit-secure-field":"sample-private-edit"}),
        ];
        let record = walk_capturing(device, &product, "/", &steps, "", |_| false)?;
        let states = record["walk"].as_array().unwrap();
        let check_value = |index: usize, expected: &str| {
            assert_eq!(
                states[index]["edit"]["text"], expected,
                "step {index}: {record}"
            );
            let model = format!("Model: {expected}");
            assert!(
                shown_label(&states[index], model.trim_end()),
                "step {index}: {record}"
            );
        };
        check_value(1, "MIXED");
        check_value(2, "MIXEDx");
        assert_eq!(states[2]["fieldWrites"], 0, "{record}");
        check_value(3, "");
        check_value(4, "Assigned");
        assert_eq!(states[4]["edit"]["focused"], true, "{record}");
        assert_eq!(states[6]["postedBeforeEcho"], 1, "{record}");
        check_value(7, "ja");
        assert_eq!(states[7]["edit"]["focused"], false, "{record}");
        assert_eq!(states[7]["fieldWrites"], 1, "{record}");
        check_value(8, "jak");
        assert_eq!(states[10]["postedBeforeEcho"], 1, "{record}");
        assert!(states[11]["edit"].is_null(), "{record}");
        assert!(shown_label(&states[11], "Model: j"), "{record}");
        check_value(12, "j");
        assert!(states[12]["fieldWrites"].is_null(), "{record}");
        check_value(13, "After remount");
        assert!(shown_label(&states[14], "Private length: 19"), "{record}");
        assert!(!record.to_string().contains("sample-private-edit"));
        if development {
            assert_eq!(states[14]["secureCapture"], true, "secure turn leaked");
        }
        eprintln!("development={development}: uppercase and continued edit, submit clear, focused assignment, pending blur, retired edit and secure capture passed");

        let queued = [
            json!({"probe-field-writes":"yes", "append-text":"j"}),
            json!({"append-text":"a", "type-before-answer":"c", "deliver-held":"yes"}),
            json!({"append-text":"k"}),
        ];
        let record = walk_capturing(device, &product, "/", &queued, "", |_| false)?;
        let states = record["walk"].as_array().unwrap();
        assert_eq!(states[1]["postedBeforeEcho"], 2, "{record}");
        assert_eq!(states[2]["edit"]["text"], "jac", "{record}");
        assert!(shown_label(&states[2], "Model: jac"), "{record}");
        assert_eq!(states[2]["fieldWrites"], 0, "{record}");
        assert_eq!(states[3]["edit"]["text"], "jack", "{record}");
        assert!(shown_label(&states[3], "Model: jack"), "{record}");
        eprintln!("development={development}: two queued edit answers wrote no text");
    }
    Ok(())
}
