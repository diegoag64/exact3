use super::{build, fixture, json, last, prepare_native, walk, Options, Result, Simulator};

#[test]
#[ignore = "reads the native field and keyboard through a routed update on an owned simulator"]
fn installing_entries_preserves_the_focused_stack() -> Result<()> {
    prepare_native()?;
    let source = fixture("painted-focus", include_str!("painted_focus.contract"));
    let mut device = Simulator::create()?;
    let steps = [json!({"focus":"Draft"}), json!({"press":"Show detail"})];
    let mut mismatches = Vec::new();
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "painted-focus",
            &source,
        )?;
        let record = walk(&mut device, &product, "/", &steps, "")?;
        let states = record["walk"].as_array().unwrap();
        assert_eq!(states.len(), 3, "{record}");
        let before = &states[1]["field"];
        let row = last(&record);
        let after = &row["field"];
        assert_eq!(states[1]["refusal"], "");
        assert_eq!(row["refusal"], "");
        assert_eq!(before["focused"], true, "{before}");
        assert_eq!(before["keyboard"], true, "{before}");
        let outlet = before["outlet"].as_u64().unwrap();
        assert_ne!(outlet, 0);
        assert!(
            row["labels"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| l["text"] == "Details" && l["shown"] == true),
            "{row}"
        );
        eprintln!(
            "focused dev={development}: {before} -> {after}, work {}",
            row["work"]
        );
        if before != after {
            mismatches.push(format!(
                "development={development}: focused stack changed {before} -> {after}"
            ));
        }
        let moves = row["work"][format!("navigation-insert-{outlet}")]
            .as_u64()
            .unwrap_or(0);
        if development && moves != 0 {
            mismatches.push(format!("development: focused outlet moved {moves} times"));
        }
        if development {
            let seeded = walk(
                &mut device,
                &product,
                "/",
                &steps,
                "installs-fallback-parent",
            )?;
            let row = last(&seeded);
            assert_eq!(row["refusal"], "");
            assert_eq!(row["work"][format!("navigation-insert-{outlet}")], 1);
            assert_ne!(row["field"]["ownerBranch"], before["ownerBranch"]);
            eprintln!("installs-fallback-parent: refused for moving the focused stack");
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    device.delete()
}
