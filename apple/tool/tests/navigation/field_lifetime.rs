use super::*;

#[test]
#[ignore = "runs Return, edit, revert and blur through both UIKit builds"]
fn a_change_only_field_keeps_its_return_value_as_the_next_baseline() -> Result<()> {
    prepare_native()?;
    let mut device = Simulator::named("field-change-return")?;
    let result = change_only_field_keeps_return_baseline(&mut device);
    let deleted = device.delete();
    result?;
    deleted
}

pub(super) fn change_only_field_keeps_return_baseline(device: &mut Simulator) -> Result<()> {
    let source = source_with(
        include_str!("field_change_return.contract"),
        "field-change-return",
        "",
        false,
        false,
    );
    let steps = [
        json!({"edit":"value"}),
        json!({"keyboard-return":"Edit"}),
        json!({"edit":"valuex"}),
        json!({"edit":"value"}),
        json!({"focus":"Other"}),
    ];
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "phase-field-change-return",
            &source,
        )?;
        for seed in if development {
            &["", "field-forgets-return-value"][..]
        } else {
            &[""][..]
        } {
            let record = walk_capturing(device, &product, "/", &steps, seed, |_| false)?;
            let states = record["walk"].as_array().unwrap();
            assert_eq!(states[1]["keepsUIKitReturn"], false, "{record}");
            assert_eq!(states[2]["edit"]["focused"], true, "{record}");
            assert!(shown_label(&states[2], "Change: value (1)"), "{record}");
            let last = &states[5];
            assert_eq!(last["edit"]["focused"], false, "{record}");
            assert!(shown_label(last, "Returns: 1"), "{record}");
            let expected = if seed.is_empty() {
                "Change: value (1)"
            } else {
                "Change: value (2)"
            };
            assert!(shown_label(last, expected), "{expected}: {record}");
            eprintln!("development={development} seed={seed:?}: {expected}");
        }
    }
    Ok(())
}

#[test]
#[ignore = "checks the relative order of native text and field answers in both publications"]
fn controlled_field_answer_identity() -> Result<()> {
    prepare_native()?;
    let mut device = Simulator::named(&format!("field-answers-{}", std::process::id()))?;
    let result = field_answer_identity(&mut device);
    let deleted = device.delete();
    result?;
    deleted
}

pub(super) fn field_answer_identity(device: &mut Simulator) -> Result<()> {
    let source = source_with(
        include_str!("field_lifetime.contract"),
        "field-answers",
        "",
        false,
        false,
    );
    let mut failures = Vec::new();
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
            json!({"focus":"Edit", "edits":"mixed,mixedx", "buffer-before-ack":"mixedxq"}),
            json!({"press":"Submit"}),
            json!({"edits":"Draft earlier,Draft later", "press":"Earlier"}),
        ];
        let record = walk_capturing(device, &product, "/", &steps, "", |_| false)?;
        let states = record["walk"].as_array().unwrap();
        if states[0]["ackBeforeBuffer"] != true
            || states[0]["textBeforeBuffer"] != "mixedx"
            || states[0]["modelBeforeBuffer"] != "Model: MIXED"
            || states[1]["edit"]["text"] != "mixedx"
            || !shown_label(&states[1], "Model: mixedx")
        {
            failures.push(format!(
                "development={development}: the older answer must leave the newer post visible, then replace the undelivered suffix: {record}"
            ));
        }
        if states[3]["edit"]["text"] != "Draft earlier"
            || !shown_label(&states[3], "Model: Draft earlier")
        {
            failures.push(format!(
                "development={development}: a program write equal to an older delivered text must reach the editor: {record}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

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
            let seed = "field-extra-work";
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
                        let visits = state["work"]["field-answer"].as_u64().unwrap_or(0);
                        assert_eq!(visits == 1, variant.is_empty(), "edit {}", step + 1);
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
                    let answers = assignment["work"]["field-answer"].as_u64().unwrap_or(0);
                    let elapsed: f64 = states[1..=edits]
                        .iter()
                        .map(|state| state["milliseconds"].as_f64().unwrap())
                        .sum();
                    eprintln!("{edits} marked edits seed={variant:?}: {answers} entries for assignment, {elapsed:.2} ms across edits");
                    if variant.is_empty() && answers != 1 {
                        findings.push(format!(
                            "{edits} marked edits visit {answers} entries for one assignment"
                        ));
                    } else if variant == seed {
                        assert!(answers > 1, "the seed revisits the answer");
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
            assert_eq!(states[1]["postedBeforeEcho"], 2, "{record}");
            assert_eq!(states[1]["beforeEcho"], "jac", "{record}");
            assert_eq!(states[2]["edit"]["focused"], true, "{record}");
            assert_eq!(states[1]["firstAnswerModel"], "Model: ja", "{record}");
            let after = &states[1]["firstAnswerEditor"];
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
                assert_eq!(writes, 2, "{record}");
                assert_eq!(final_text, "jacket", "{record}");
                assert!(shown_label(&states[5], "Model: jacket"), "{record}");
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

pub(super) fn image_field_queue_walk(device: &mut Simulator) -> Result<()> {
    let source = source_with(
        include_str!("image_field.contract"),
        "image-field",
        "",
        false,
        false,
    );
    let mut findings = Vec::new();
    for development in [true, false] {
        let product = build::build_image_field_probe(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "phase-image-field",
            &source,
        )?;
        let steps = [
            json!({"image-field-turn": "post"}),
            json!({"image-field-turn": "next"}),
        ];
        for seed in ["", "image-field-engine-only"] {
            let record = walk_capturing(device, &product, "/", &steps, seed, |_| false)?;
            let states = record["walk"].as_array().unwrap();
            let (first, second) = (&states[0]["imageFieldTurn"], &states[1]["imageFieldTurn"]);
            let passes = first == &json!({"queued": true, "editor": "ab"})
                && shown_label(&states[1], "Model: a")
                && second == &json!({"queued": false, "editor": "ab"})
                && shown_label(&states[2], "Model: ab");
            eprintln!("image field development={development} seed={seed:?}: {first} then {second}");
            if seed.is_empty() && !passes {
                findings.push(format!("the first take must keep the parked ab: {record}"));
            }
            if !seed.is_empty() {
                assert_eq!(first, &json!({"queued": false, "editor": "a"}), "{record}");
                assert!(!passes);
            }
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    Ok(())
}
