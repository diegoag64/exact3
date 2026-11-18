use super::{build, fixture, json, last, prepare_native, walk, Options, Result, Simulator, Value};

pub(super) fn samples(record: &Value, points: &[[f64; 2]]) -> Vec<[u8; 3]> {
    let path = last(record)["screenshot"].as_str().unwrap();
    let image = super::super::Screenshot::open(std::path::Path::new(path));
    let scale = record["scale"].as_f64().unwrap();
    points
        .iter()
        .map(|[x, y]| image.pixel((x * scale) as usize, (y * scale) as usize))
        .collect()
}

pub(super) fn near(actual: [u8; 3], expected: [u8; 3]) -> bool {
    actual
        .into_iter()
        .zip(expected)
        .all(|(a, b)| a.abs_diff(b) <= 16)
}

pub(super) use super::super::set_appearance as appearance;

#[test]
#[ignore = "compares border and appearance-dependent backgrounds on an owned simulator"]
fn only_an_opaque_fill_clears_the_current_screen_backing() -> Result<()> {
    prepare_native()?;
    let mut device = Simulator::create()?;
    let base = include_str!("painted_backing.contract");
    let border = "border-width=4 border-style=\"solid\" border-color=\"#168acd\"";
    assert_eq!(base.matches(border).count(), 1);
    let mut mismatches = Vec::new();
    for (name, paint) in [
        ("border", border),
        ("radius", "border-radius=12"),
        (
            "light-only",
            "background-color=\"light-dark(#168acd,transparent)\"",
        ),
    ] {
        let source = fixture(&format!("backing-{name}"), &base.replacen(border, paint, 1));
        for development in [true, false] {
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                &format!("painted-backing-{name}"),
                &source,
            )?;
            for style in ["light", "dark"] {
                appearance(&device, style)?;
                let confirmation = [json!({"appearance": style})];
                let steps = if name == "light-only" {
                    &[][..]
                } else {
                    &confirmation
                };
                let record = walk(&mut device, &product, "/", steps, "")?;
                let actual = last(&record);
                assert_eq!(actual["refusal"], "");
                let wanted = if name == "light-only" && style == "light" {
                    0.
                } else {
                    1.
                };
                let expected = if wanted == 0. {
                    [22, 138, 205]
                } else if style == "light" {
                    [255; 3]
                } else {
                    [0; 3]
                };
                let pixels = samples(&record, &[[100., 220.], [200., 430.], [300., 660.]]);
                eprintln!(
                    "{name} development={development} {style}: {} {pixels:?}",
                    actual["stack"]
                );
                if actual["stack"]["backing"].as_f64() != Some(wanted) {
                    mismatches.push(format!(
                        "{name} development={development} {style}: {} backing, expected {wanted}",
                        actual["stack"]["backing"]
                    ));
                }
                if pixels.iter().any(|&rgb| !near(rgb, expected)) {
                    mismatches.push(format!("{name} development={development} {style}: screen pixels {pixels:?}, expected {expected:?}"));
                }
                if development && name == "border" && style == "dark" {
                    let seed = walk(&mut device, &product, "/", &[], "root-paint-clears-nonfill")?;
                    let stack = &last(&seed)["stack"];
                    assert_eq!(last(&seed)["refusal"], "");
                    assert_eq!(stack["parent"], actual["stack"]["parent"]);
                    assert_eq!(stack["frame"], actual["stack"]["frame"]);
                    assert_eq!(stack["backing"], 0);
                    assert!(samples(&seed, &[[200., 430.]])
                        .iter()
                        .all(|&rgb| near(rgb, [219, 23, 105])));
                    eprintln!("root-paint-clears-nonfill: refused for backing and presented underlay colour");
                }
                if name == "light-only" && style == "light" {
                    let steps = [json!({"appearance":"dark"}), json!({"appearance":"light"})];
                    let live = walk(&mut device, &product, "/", &steps, "")?;
                    let backings: Vec<_> = live["walk"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|row| row["stack"]["backing"].as_i64().unwrap())
                        .collect();
                    assert_eq!(
                        backings,
                        [0, 1, 0],
                        "live appearance development={development}"
                    );
                }
            }
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    device.delete()
}
