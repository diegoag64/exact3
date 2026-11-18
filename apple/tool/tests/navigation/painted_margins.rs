use super::{
    build, fixture, last,
    painted_backing::{appearance, near, samples},
    prepare_native, walk, Options, Result, Simulator,
};

#[test]
#[ignore = "reads external screen, bar and safe-area pixels in light and dark appearance"]
fn the_navigation_view_shows_the_root_fill_in_its_margins() -> Result<()> {
    prepare_native()?;
    let source = fixture("painted-margins", include_str!("painted_margins.contract"));
    let mut device = Simulator::create()?;
    let mut failures = Vec::new();
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "painted-margins",
            &source,
        )?;
        for style in ["light", "dark"] {
            appearance(&device, style)?;
            let reading = walk(&mut device, &product, "/", &[], "")?;
            let record = last(&reading);
            let stack = &record["stack"];
            assert_eq!(record["refusal"], "");
            assert_eq!(stack["parent"], "SceneBox");
            let width = stack["navigationFrame"][2].as_f64().unwrap();
            let height = stack["navigationFrame"][3].as_f64().unwrap();
            let bar_y = stack["bar"][1].as_f64().unwrap();
            let bar_height = stack["bar"][3].as_f64().unwrap();
            assert!(bar_y >= 0. && bar_height >= 30., "{stack}");
            let points = [
                [40., 20.],
                [width - 50., 20.],
                [30., bar_y + bar_height / 2.],
                [width - 35., bar_y + bar_height / 2.],
                [width / 3., height * 0.4],
                [width * 0.7, height * 0.7],
                [40., height - 14.],
            ];
            let colors = samples(&reading, &points);
            eprintln!("root margins dev={development} {style}: {stack} {colors:?}");
            for (point, color) in points.into_iter().zip(colors) {
                if !near(color, [190, 41, 109]) {
                    failures.push(format!(
                        "dev={development} {style}: root point {point:?} had {color:?}"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    device.delete()
}
