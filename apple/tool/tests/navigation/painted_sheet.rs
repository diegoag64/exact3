use super::{
    build, fixture, json, last,
    painted_backing::{appearance, near, samples},
    prepare_native, walk, Options, Result, Simulator,
};

#[test]
#[ignore = "presents a commanded sheet and checks its routed UIKit subtree on an owned simulator"]
fn a_painted_stack_stays_inside_its_sheet() -> Result<()> {
    prepare_native()?;
    let source = fixture("painted-sheet", include_str!("painted_sheet.contract"));
    let mut device = Simulator::create()?;
    let steps = [json!({"press":"Open sheet"})];
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "painted-sheet",
            &source,
        )?;
        for style in ["light", "dark"] {
            appearance(&device, style)?;
            let record = walk(&mut device, &product, "/", &steps, "")?;
            let row = last(&record);
            let stack = &row["stack"];
            eprintln!("sheet dev={development} {style}: {stack}");
            assert_eq!(row["refusal"], "");
            assert_eq!(stack["insidePresentedController"], true, "{row}");
            assert_eq!(stack["ownedByPresentedController"], true, "{row}");
            assert!(
                row["labels"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|l| l["text"] == "Sheet screen" && l["shown"] == true),
                "{row}"
            );
            let f = &stack["frame"];
            let point = [
                f[0].as_f64().unwrap() + f[2].as_f64().unwrap() / 2.,
                f[1].as_f64().unwrap() + 42.,
            ];
            let colors = samples(&record, &[point]);
            assert!(near(colors[0], [22, 138, 205]), "{colors:?} {stack}");
            if development && style == "light" {
                let seed = walk(
                    &mut device,
                    &product,
                    "/",
                    &steps,
                    "lifts-stack-outside-wrapper",
                )?;
                assert_eq!(last(&seed)["refusal"], "");
                assert_eq!(last(&seed)["stack"]["insidePresentedController"], false);
                eprintln!("lifts-stack-outside-wrapper: refused for sheet containment");
            }
        }
    }
    device.delete()
}
