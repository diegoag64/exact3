//! A UIKit publication of a recorded list, compared with direct Core Graphics.
use exact_apple_tool::{
    build::Product, root, run, sdk_tool, simulator::Simulator, strings, Result,
};
use std::{fs, path::Path};

#[test]
#[ignore = "builds and renders a UIKit canvas on the simulator"]
fn recorded_canvas_matches_core_graphics() -> Result<()> {
    let folder = root().join("target/lane/canvas-fixture");
    let products = [build(&folder, false)?, build(&folder, true)?];
    let mut simulator = Simulator::named(&format!("canvas-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        for (product, development) in products.iter().zip([false, true]) {
            simulator.install(product)?;
            for (seed, refusal) in [
                ("control", ""),
                ("drop-rect", "cold pixels"),
                ("ignore-transform", "cold pixels"),
                ("stale-list", "live pixels"),
                ("quiet-redraw", "unrelated publication redrew"),
            ] {
                if !development && seed != "control" {
                    continue;
                }
                let file = simulator.documents(product)?.join("canvas.json");
                if file.exists() {
                    fs::remove_file(file).map_err(|error| error.to_string())?;
                }
                let pid = simulator.start(product, &["--canvas-seed", seed])?;
                let row = simulator.tree(product, "canvas.json", pid);
                simulator.stop(pid)?;
                let row = row?;
                let failures = row["failures"]
                    .as_array()
                    .ok_or("missing fixture failures")?;
                eprintln!("development={development}, {seed}: {row}");
                assert_eq!(row["measurements"].as_array().unwrap().len(), 2);
                if refusal.is_empty() {
                    assert!(failures.is_empty(), "{row}");
                } else {
                    assert!(
                        failures
                            .iter()
                            .filter_map(|failure| failure.as_str())
                            .any(|failure| failure.starts_with(refusal)),
                        "seed {seed} did not produce {refusal}: {row}"
                    );
                }
            }
        }
        Ok(())
    })();
    let deleted = simulator.delete();
    result?;
    deleted
}

fn build(folder: &Path, development: bool) -> Result<Product> {
    let variant = if development {
        "development"
    } else {
        "release"
    };
    let bundle = folder.join(variant).join("Canvas.app");
    let executable = bundle.join("Canvas");
    let identifier = format!("org.exact.canvas.fixture.{variant}");
    fs::create_dir_all(&bundle).map_err(|error| error.to_string())?;
    fs::write(
        bundle.join("Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Canvas</string>
<key>CFBundleIdentifier</key><string>{identifier}</string>
<key>CFBundleName</key><string>Canvas</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>MinimumOSVersion</key><string>16.0</string>
<key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/>
</dict></plist>"#
        ),
    )
    .map_err(|error| error.to_string())?;
    let sdk = sdk_tool(
        "xcrun",
        &strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )?;
    let mut args = strings(&[
        "--sdk",
        "iphonesimulator",
        "swiftc",
        "-Osize",
        "-whole-module-optimization",
        "-sdk",
        &sdk,
        "-target",
        "arm64-apple-ios16.0-simulator",
    ]);
    if development {
        args.extend(strings(&["-D", "CANVAS_DEVELOPMENT"]));
    }
    let generated = bundle.parent().unwrap().join("Recording.swift");
    fs::write(&generated, fixture_recordings()?).map_err(|error| error.to_string())?;
    args.extend(
        [
            generated,
            root().join("apple/canvas/swift/CanvasPublication.swift"),
            root().join("apple/canvas/swift/CanvasView.swift"),
            root().join("apple/tool/tests/canvas/Fixture.swift"),
        ]
        .map(|path| path.display().to_string()),
    );
    args.extend(["-o".into(), executable.display().to_string()]);
    run("xcrun", &args)?;
    Ok(Product {
        bundle,
        executable,
        identifier,
        executable_bytes: 0,
        bundle_bytes: 0,
        ledger: Default::default(),
    })
}

#[test]
fn recorded_commands_admit_the_map_subset_and_name_unsupported_operations() {
    use exact_apple_tool::recorded_canvas::commands;
    use exact_canvas::list::{Op, Writer};

    let mut map = Writer::new();
    map.op(Op::ClearRect, &[0., 0., 240., 180.]);
    map.op(Op::FillColor, &[191., 191., 191., 1.]);
    map.op(Op::FillRect, &[118.5, 26., 3., 128.]);
    let encoded = map.finish();
    assert_eq!(commands(&encoded).unwrap().len(), 3);
    assert!(commands(&encoded[..encoded.len() - 1])
        .unwrap_err()
        .contains("FillRect"));

    for (op, operands) in [
        (Op::FillText, &[][..]),
        (Op::FillGradient, &[1.][..]),
        (Op::SetTransform, &[0., 0., 0., 0., 0., 0.][..]),
        (Op::FillColor, &[256., 0., 0., 1.][..]),
    ] {
        let mut list = Writer::new();
        list.op(op, operands);
        let refusal = commands(&list.finish()).unwrap_err();
        assert!(refusal.contains(op.name()), "{refusal}");
    }
}

fn fixture_recordings() -> Result<String> {
    use exact_apple_tool::recorded_canvas::commands;
    use exact_canvas::Context2d;
    use std::fmt::Write;

    let mut swift = "import CoreGraphics\nfunc recordedCommands(_ stamps: Int, _ revision: UInt64) -> [CanvasCommand] {\n    switch (stamps, revision) {\n".to_string();
    for stamps in [1, 16] {
        for (revision, color) in [(1, "#ff0000"), (2, "#0000ff")] {
            let drawing = Context2d::new();
            drawing
                .set_transform(1.5, 0., 0., 1., 4., 3.)
                .map_err(|error| format!("{error:?}"))?;
            drawing.set_fill_style_str(color);
            drawing.set_stroke_style_str("#000000");
            drawing.set_line_width(2.);
            for index in 0..stamps {
                let x = f64::from(index % 4) * 12.;
                let y = f64::from(index / 4) * 12.;
                drawing.begin_path();
                drawing.move_to(x + 1., y + 1.);
                drawing.line_to(x + 8., y + 1.);
                drawing.quadratic_curve_to(x + 10., y + 8., x + 8., y + 8.);
                drawing.bezier_curve_to(x + 8., y + 10., x + 3., y + 8., x + 1., y + 8.);
                drawing.close_path();
                drawing.fill();
                drawing.stroke();
            }
            drawing.fill_rect(1., 12., 6., 3.);
            drawing.stroke_rect(9., 12., 3., 4.);
            drawing.clear_rect(4., 4., 2., 2.);
            let lists = drawing.take_lists();
            assert_eq!(lists.len(), 1);
            let commands = commands(&lists[0])?;
            assert!(commands.len() >= 8 * stamps as usize);
            writeln!(
                swift,
                "    case ({stamps}, {revision}): return [\n        {}\n    ]",
                commands.join(",\n        ")
            )
            .unwrap();
        }
    }
    swift.push_str("    default: preconditionFailure(\"missing fixture recording\")\n    }\n}\n");
    Ok(swift)
}

#[test]
fn unsupported_canvases_are_named_before_bundle_assembly() -> Result<()> {
    use exact_apple_tool::build::{build_app_from, Options};

    let folder = root().join("target/lane/canvas-admission");
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let source = folder.join("app.contract");
    fs::copy(root().join("apps/hello/app.json"), folder.join("app.json"))
        .map_err(|error| error.to_string())?;
    fs::write(
        &source,
        r#"component Fixture
  view
    column
      canvas surface=artwork width=24 height=24
      canvas width=24 height=24
"#,
    )
    .map_err(|error| error.to_string())?;
    for development in [false, true] {
        let error = build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "canvas-admission",
            &source,
        )
        .unwrap_err();
        let name = error.to_string();
        assert!(name.contains("UIKit cannot present Canvas"), "{name}");
        assert!(
            name.contains("`artwork`") && name.contains("without a surface"),
            "{name}"
        );
        assert!(matches!(error, exact_apple_tool::Failure::Findings(_)));
    }
    Ok(())
}
