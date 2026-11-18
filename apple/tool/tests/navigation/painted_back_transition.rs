use super::{
    build, fixture, json, last, painted_backing::appearance, prepare_native, walk, Options, Result,
    Simulator,
};

#[test]
#[ignore = "reads the entering controller's backing at the start of a native Back transition"]
fn back_starts_with_an_opaque_entering_controller() -> Result<()> {
    prepare_native()?;
    let source = fixture(
        "painted-back-transition",
        include_str!("painted_back_transition.contract"),
    );
    let mut device = Simulator::create()?;
    let steps = [json!({"press":"Show detail"}), json!({"back":"true"})];
    let mut mismatches = Vec::new();
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "painted-back-transition",
            &source,
        )?;
        for style in ["light", "dark"] {
            appearance(&device, style)?;
            let record = walk(&mut device, &product, "/", &steps, "")?;
            let states = record["walk"].as_array().unwrap();
            assert_eq!(states.len(), 3, "{record}");
            assert_eq!(
                states[1]["stack"]["entryBackings"]
                    .as_array()
                    .unwrap()
                    .len(),
                2
            );
            assert_eq!(last(&record)["refusal"], "");
            assert_eq!(
                last(&record)["stack"]["entryBackings"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
            eprintln!(
                "Back dev={development} {style}: initial {}, pushed {}, entering={}, last {}",
                states[0]["stack"]["entryBackings"],
                states[1]["stack"]["entryBackings"],
                states[1]["enteringBacking"],
                last(&record)["stack"]["entryBackings"]
            );
            if states[1]["enteringBacking"] != 1 {
                mismatches.push(format!("development={development} {style}: Back starts with {} backing, expected system backing", states[1]["enteringBacking"]));
            }
            if development && style == "light" {
                let seeded = walk(&mut device, &product, "/", &steps, "keeps-covered-backing")?;
                assert_eq!(last(&seeded)["refusal"], "");
                assert_eq!(seeded["walk"][1]["enteringBacking"], 0);
                assert_eq!(seeded["walk"][1]["stack"]["backing"], 1);
                eprintln!("keeps-covered-backing: refused at the start of Back");
            }
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    device.delete()
}
