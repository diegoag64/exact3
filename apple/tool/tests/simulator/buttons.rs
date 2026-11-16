use super::*;
use exact_scene::{flag, Font, Kind, Label, TextColour};

pub fn programs() -> Vec<Value> {
    let mut plain = list();
    plain.items[1].node.kind = Kind::Button as u32;
    plain.items[1].node.width = 117.;
    plain.items[1].node.height = 51.;
    plain.sides.labels.insert(
        1,
        (
            Label {
                node: 1,
                ..Default::default()
            },
            "Accessible action".into(),
        ),
    );
    let mut ink = plain.clone();
    ink.sides.paints.insert(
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
    ink.sides.colours.insert(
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
    ink.sides
        .fonts
        .insert(1, (Font { node: 1, size: 23. }, String::new()));
    let mut disabled = ink.clone();
    disabled.items[1].node.flags |= flag::DISABLED;
    let mut fixture = app(
        "native-button-states",
        vec![plain.clone(), ink, disabled, plain],
    );
    fixture["revisions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"environment":{"contentSize":"UICTContentSizeCategoryXXL"}}));
    vec![fixture]
}

#[test]
#[ignore = "creates and deletes its own simulator; native face and four seeded mutations"]
fn native_button_face_and_seeds() -> Result<()> {
    build::prebuild(true)?;
    let product = build::build_app(
        Options {
            reference: false,
            simulator: true,
            development: true,
        },
        "notes",
    )?;
    let mut device = Simulator::create()?;
    let cases = programs();
    super::products::install_cases(&mut device, &product, &cases)?;
    let mut failures = vec![];
    for (seed, diagnostic) in [
        ("", ""),
        ("button-ignores-colour", "button-face:"),
        ("button-keeps-enabled-face", "button-face:"),
        ("button-applier-highlight", "button-face:"),
        ("button-intrinsic-frame", "frame:"),
    ] {
        let (record, pid) = device.launch(
            &product,
            &format!("button-{seed}.json"),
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
            .ok_or("button comparison returned no rows")?;
        let errors = super::products::qualify(&cases, rows);
        eprintln!("button seed {seed:?}: {}", errors.join("\n"));
        if seed.is_empty() {
            failures.extend(errors);
        } else if !errors.iter().any(|e| e.contains(diagnostic)) {
            failures.push(format!("button seed {seed} escaped {diagnostic}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
