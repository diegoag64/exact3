use super::*;
use exact_scene::{flag, Font, Kind, TextColour};

pub fn programs() -> Vec<Value> {
    let mut plain = list();
    plain.items[1].node.kind = Kind::Field as u32;
    plain.items[1].node.flags = flag::EDITABLE | flag::FOCUSABLE;
    plain.sides.texts.insert(
        1,
        (
            exact_scene::Text {
                node: 1,
                ..Default::default()
            },
            "Field value".into(),
        ),
    );
    let mut styled = plain.clone();
    styled.sides.paints.insert(
        1,
        (
            exact_scene::Paint {
                node: 1,
                background_light: 0x334455ff,
                background_dark: 0x334455ff,
                ..Default::default()
            },
            String::new(),
        ),
    );
    styled
        .sides
        .fonts
        .insert(1, (Font { node: 1, size: 23. }, String::new()));
    styled.sides.colours.insert(
        1,
        (
            TextColour {
                node: 1,
                light: 0xff0000ff,
                dark: 0x00ff00ff,
            },
            String::new(),
        ),
    );
    let mut disabled = styled.clone();
    disabled.items[1].node.flags |= flag::DISABLED;
    let mut fixture = app(
        "native-field-states",
        vec![plain.clone(), styled, disabled, plain],
    );
    fixture["revisions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"environment":{"contentSize":"UICTContentSizeCategoryXXL"}}));
    vec![fixture]
}

#[test]
#[ignore = "creates and deletes its own simulator; platform editor with real engine input"]
fn native_text_field_and_seeds() -> Result<()> {
    let (steps, _) = super::super::notes::prepare()?;
    build::prebuild(true)?;
    let product = build::build_app(
        Options {
            reference: false,
            simulator: true,
            development: true,
        },
        "notes",
    )?;
    fs::write(
        product.bundle.join("steps.json"),
        serde_json::to_vec(&steps).unwrap(),
    )
    .unwrap();
    let mut device = Simulator::create()?;
    super::products::install_cases(&mut device, &product, &[])?;
    let mut failures = vec![];
    for (seed, message) in [
        ("", ""),
        ("field-keeps-rejected", "engine-refused"),
        ("field-resets-selection", "moves caret"),
        ("field-drops-marked", "marked text"),
        ("field-loses-responder", "loses first responder"),
        ("field-keeps-destroyed", "destroyed node"),
    ] {
        let (record, pid) = device.launch(
            &product,
            &format!("field-{seed}.json"),
            &[
                "--notes-suite",
                "--native-field-suite",
                "--applier-seed",
                seed,
            ],
        )?;
        device.stop(pid)?;
        let errors = record["fields"].as_array();
        eprintln!("field seed {seed:?}: {}", record["fields"]);
        if seed.is_empty() {
            if errors.is_none_or(|e| !e.is_empty()) {
                failures.push(format!("field control failed: {record}"));
            }
        } else if errors.is_none_or(|e| {
            !e.iter()
                .any(|e| e.as_str().is_some_and(|s| s.contains(message)))
        }) {
            failures.push(format!("field seed {seed} escaped {message}: {record}"));
        }
    }
    let cases = programs();
    super::products::install_cases(&mut device, &product, &cases)?;
    for seed in ["", "field-keeps-enabled"] {
        let (record, pid) = device.launch(
            &product,
            &format!("field-state-{seed}.json"),
            &[
                "--notes-suite",
                "--applier-fixtures",
                "--applier-seed",
                seed,
            ],
        )?;
        device.stop(pid)?;
        let rows = record["fixtures"]
            .as_array()
            .ok_or("field state comparison returned no rows")?;
        let errors = super::products::qualify(&cases, rows);
        eprintln!("field state seed {seed:?}: {}", errors.join("\n"));
        if seed.is_empty() {
            failures.extend(errors);
        } else if !errors.iter().any(|e| e.contains("enabled:")) {
            failures.push("disabled field mutation escaped its scene state check".into());
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
