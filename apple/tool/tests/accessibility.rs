//! The product screen's roles and states, read through UIKit's accessibility on a simulator,
//! equal a hand-built UIKit screen of the same content before and after each state change.
#[path = "hourly/mod.rs"]
mod hourly;
#[path = "accessibility/status.rs"]
mod status;
use exact_apple_tool::{
    build::{self, Options},
    root, run,
    simulator::Simulator,
    strings, Result,
};
use std::fs;

#[test]
#[ignore = "builds the product screen and presents it on a dedicated simulator"]
fn the_product_screen_reads_as_a_hand_built_uikit_screen_through_each_state_change() -> Result<()> {
    hourly::catalogue(true)?;
    let options = Options {
        simulator: true,
        development: true,
        reference: false,
    };
    let product = build::build_app(options, "product-tabs")?;
    let resident = build::build_resident_from(
        "accessibility",
        &root().join("target/accessibility-resident"),
        &root().join("apps/product-tabs/app.contract"),
    )?;
    let mut device = Simulator::named(&format!("accessibility-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        for (kind, product) in [("app", &product), ("resident", &*resident)] {
            device.install(product)?;
            let out = root().join("target/accessibility");
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            // Each seed mutates one behaviour the presenter claims; the check must name it.
            for (seed, refusal) in [
                ("control", ""),
                ("steals-inline-dialog", "tree after Delete item"),
                ("modal-without-name", "announcements:"),
                ("tab-without-selected", "tree first revision"),
                ("recreates-on-state", "identity after Reviews"),
                ("hidden-reachable", "tree after Hide promo"),
                ("dialog-behind-reachable", "tree after Delete item"),
                ("container-swallows", "tree first revision"),
                ("progress-keeps-value", "tree after Upload more"),
            ] {
                let report = device.documents(product)?.join("accessibility.json");
                let _ = fs::remove_file(&report);
                let socket = socket_path("product");
                let witness = root().join("target/accessibility-witness");
                let _ = fs::remove_file(&socket);
                let pid = device.start(
                    product,
                    &[
                        "--accessibility-suite",
                        "--applier-seed",
                        seed,
                        "--host-socket",
                        socket.to_str().unwrap(),
                        "--host-witness",
                        witness.to_str().unwrap(),
                    ],
                )?;
                let _stream = if kind == "resident" {
                    Some(open_resident(pid, "product")?)
                } else {
                    None
                };
                let row = device.tree(product, "accessibility.json", pid)?;
                device.stop(pid)?;
                fs::write(
                    out.join(format!("{kind}-{seed}.json")),
                    serde_json::to_vec_pretty(&row).unwrap(),
                )
                .map_err(|e| e.to_string())?;
                let failures: Vec<String> = row["failures"]
                    .as_array()
                    .ok_or("the report has no failures")?
                    .iter()
                    .map(|f| f.as_str().unwrap_or_default().to_string())
                    .collect();
                eprintln!("{kind} {seed}: {failures:?}");
                if refusal.is_empty() {
                    assert!(failures.is_empty(), "control: {failures:#?}");
                    assert_eq!(
                        row["steps"].as_array().map(Vec::len),
                        Some(11),
                        "every state compared"
                    );
                } else {
                    assert!(
                        failures.iter().any(|f| f.starts_with(refusal)),
                        "seed {seed} escaped: {failures:#?}"
                    );
                }
            }
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}

/// Selection by use, read from the device link maps: the fixture links the reader of state and its publisher; hello links neither
/// (the device ratchet holds hello's bytes).
#[test]
#[ignore = "links the product screen's device product from the prepared catalogue"]
fn the_product_screen_links_the_reader_of_state_and_hello_does_not() -> Result<()> {
    hourly::catalogue(false)?;
    let live = |map: &str, symbol: &str| {
        map.lines()
            .any(|l| l.ends_with(symbol) && !l.starts_with("<<dead>>"))
    };
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let hello = build::build(options)?;
    let product = build::build_app(options, "product-tabs")?;
    let map = |p: &build::Product| {
        String::from_utf8_lossy(&fs::read(p.bundle.parent().unwrap().join("link.map")).unwrap())
            .into_owned()
    };
    for symbol in ["_exact_links_accessibility_walk", "exact_scene6access4read"] {
        assert!(live(&map(&product), symbol), "the fixture links {symbol}");
        assert!(!live(&map(&hello), symbol), "hello links {symbol}");
    }
    let source = mixed_source()?;
    let mixed = build::build_app_from(options, "image-accessibility", &source)?;
    let images = build::build_app(options, "apple-images")?;
    for (product, expected) in [(&mixed, true), (&images, false), (&hello, false)] {
        assert_eq!(
            live(&map(product), "_exact_images_clock_shown_take_accessible"),
            expected
        );
        assert_eq!(
            live(&map(product), "exact_scene_images6access4read"),
            expected
        );
    }
    eprintln!(
        "mixed device: executable {} bytes, bundle {} bytes; state reader selected by use",
        mixed.executable_bytes, mixed.bundle_bytes
    );
    eprintln!(
        "product-tabs: executable {} bytes, bundle {} bytes",
        product.executable_bytes, product.bundle_bytes
    );
    eprintln!(
        "hello: executable {} bytes, bundle {} bytes",
        hello.executable_bytes, hello.bundle_bytes
    );
    Ok(())
}

fn socket_path(fixture: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "accessibility-{fixture}-{}.sock",
        std::process::id()
    ))
}

#[test]
fn the_resident_accessibility_socket_names_its_fixture() {
    let expected = format!("accessibility-products-{}.sock", std::process::id());
    let path = socket_path("products");
    assert_eq!(
        path.file_name().and_then(|name| name.to_str()),
        Some(expected.as_str())
    );
}

fn open_resident(_pid: i32, fixture: &str) -> Result<std::os::unix::net::UnixStream> {
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixStream,
        time::{Duration, Instant},
    };
    let until = Instant::now() + Duration::from_secs(30);
    let mut stream = loop {
        match UnixStream::connect(socket_path(fixture)) {
            Ok(s) => break s,
            Err(e) if Instant::now() >= until => return Err(e.to_string().into()),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(b"{\"open\":\"/\"}\n")
        .map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(&mut stream)
        .read_line(&mut reply)
        .map_err(|e| e.to_string())?;
    let value: serde_json::Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    assert!(value.get("error").is_none(), "{value}");
    Ok(stream)
}

#[test]
#[ignore = "presents an image inside a tab panel in release and in the shared development host"]
fn images_and_accessibility_share_the_published_state() -> Result<()> {
    hourly::catalogue(true)?;
    let source = mixed_source()?;
    let release = build::build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "image-accessibility",
        &source,
    )?;
    let resident = build::build_resident_from(
        "mixed",
        &root().join("target/image-accessibility-resident"),
        &source,
    )?;
    let mut device = Simulator::named(&format!("image-accessibility-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        for (kind, product) in [("release", &release), ("resident", &*resident)] {
            device.install(product)?;
            for seed in if kind == "release" {
                vec!["control"]
            } else {
                vec!["control", "tab-without-selected"]
            } {
                let report = device.documents(product)?.join("image-accessibility.json");
                let _ = fs::remove_file(&report);
                let socket = socket_path("images");
                let _ = fs::remove_file(&socket);
                let witness = root().join("target/mixed-witness");
                let pid = device.start(
                    product,
                    &[
                        "--image-accessibility-suite",
                        "--applier-seed",
                        seed,
                        "--host-socket",
                        socket.to_str().unwrap(),
                        "--host-witness",
                        witness.to_str().unwrap(),
                    ],
                )?;
                let _stream = if kind == "resident" {
                    Some(open_resident(pid, "images")?)
                } else {
                    None
                };
                let row = device.tree(product, "image-accessibility.json", pid)?;
                device.stop(pid)?;
                eprintln!("mixed {kind} {seed}: {row}");
                if seed == "control" {
                    assert_eq!(row["failures"], serde_json::json!([]));
                    assert_eq!(row["steps"].as_array().unwrap().len(), 2);
                } else {
                    assert!(row["failures"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|s| s.as_str().unwrap().contains("tab selected")));
                }
                // Created here: no other test may be assumed to have run first.
                fs::create_dir_all(root().join("target/lane")).map_err(|e| e.to_string())?;
                fs::write(
                    root().join(format!("target/lane/mixed-{kind}-{seed}.json")),
                    serde_json::to_vec_pretty(&row).unwrap(),
                )
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}

fn mixed_source() -> Result<std::path::PathBuf> {
    let source = root().join("target/image-accessibility-source");
    fs::create_dir_all(&source).map_err(|e| e.to_string())?;
    fs::copy(
        root().join("apple/tool/tests/images/accessibility.contract"),
        source.join("app.contract"),
    )
    .map_err(|e| e.to_string())?;
    fs::copy(root().join("apps/hello/app.json"), source.join("app.json"))
        .map_err(|e| e.to_string())?;
    Ok(source.join("app.contract"))
}

#[test]
#[ignore = "XCTest reads the mounted leaves of a hidden row from outside both publications"]
fn a_hidden_viewless_row_keeps_its_leaves_out_of_automation() -> Result<()> {
    hourly::catalogue(true)?;
    let tests = root().join("apple/tool/tests");
    let fixture = tests.join("accessibility");
    let temp = root()
        .join("target/hidden-row-xctest")
        .join(std::process::id().to_string());
    let project = temp.join("Observe.xcodeproj");
    let scheme = "xcshareddata/xcschemes/Observe.xcscheme";
    fs::create_dir_all(project.join(scheme).parent().unwrap()).map_err(|e| e.to_string())?;
    let template = tests.join("dialog_access/Observe.xcodeproj");
    for path in ["project.pbxproj", scheme] {
        fs::copy(template.join(path), project.join(path)).map_err(|e| e.to_string())?;
    }
    fs::copy(fixture.join("Observe.swift"), temp.join("Observe.swift"))
        .map_err(|e| e.to_string())?;
    let products = [true, false].map(|development| {
        build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "hidden-row-access",
            &fixture.join("hidden-row.contract"),
        )
    });
    let derived = temp.join("build");
    let common = strings(&[
        "-project",
        project.to_str().unwrap(),
        "-scheme",
        "Observe",
        "-derivedDataPath",
        derived.to_str().unwrap(),
        "-jobs",
        "6",
        "-parallel-testing-enabled",
        "NO",
        "ARCHS=arm64",
        "CODE_SIGNING_ALLOWED=NO",
    ]);
    let mut command = common.clone();
    command.extend(strings(&[
        "-destination",
        "generic/platform=iOS Simulator",
        "-quiet",
        "build-for-testing",
    ]));
    run("xcodebuild", &command)?;
    let mut device =
        Simulator::named_for_automation(&format!("hidden-row-{}", std::process::id()))?;
    let [development, release] = products;
    let development = development?;
    device.install(&development)?;
    device.install(&release?)?;
    for (name, contract) in [
        ("hidden-region-access", "hidden-region.contract"),
        ("hidden-prompt-access", "hidden-prompt.contract"),
        ("self-hidden-prompt-access", "self-hidden-prompt.contract"),
    ] {
        for development in [true, false] {
            device.install(&build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                name,
                &fixture.join(contract),
            )?)?;
        }
    }
    for (seed, resize) in [
        ("control", false),
        ("hidden-visits-retained", false),
        ("control", true),
        ("hidden-rewalks-mounted", true),
    ] {
        let path = device.documents(&development)?.join("accessibility.json");
        let _ = fs::remove_file(path);
        let mut args = vec![
            "--accessibility-suite",
            "--visibility-work",
            "--applier-seed",
            seed,
        ];
        if resize {
            args.push("--visibility-resize");
        }
        let pid = device.start(&development, &args)?;
        let result = device.tree(&development, "accessibility.json", pid);
        device.stop(pid)?;
        let result = result?;
        let failures = result["failures"]
            .as_array()
            .expect("visibility work findings");
        eprintln!(
            "hidden work {seed}, resize={resize}: {}, failures {failures:?}",
            result["steps"]
        );
        let steps = result["steps"]
            .as_array()
            .expect("visibility work readings");
        assert_eq!(steps.len(), 2, "{result}");
        for (step, retained) in steps.iter().zip([8, 64]) {
            assert_eq!(step["retained"], retained, "{result}");
            assert_eq!(step["publications"], 1, "{result}");
        }
        if resize {
            for (step, retained) in steps.iter().zip([8, 64]) {
                assert_eq!(
                    step["visits"],
                    retained * if seed == "control" { 1 } else { 2 },
                    "{result}"
                );
            }
        }
        if seed == "control" {
            assert!(failures.is_empty(), "{result}");
        } else if resize {
            assert_eq!(failures.len(), 2, "{result}");
            assert!(failures.iter().all(|failure| failure
                .as_str()
                .unwrap()
                .starts_with("combined resize and hide")));
        } else {
            assert!(
                steps[1]["reads"].as_u64().is_some_and(|reads| reads > 42),
                "{result}"
            );
            assert!(
                failures.iter().any(|failure| {
                    failure
                        .as_str()
                        .is_some_and(|text| text.starts_with("hidden work with 64 retained"))
                }),
                "{result}"
            );
        }
    }
    let mut command = common;
    command.extend(strings(&[
        "-destination",
        &format!("id={}", device.id),
        "test-without-building",
    ]));
    let report = run("xcodebuild", &command);
    let report = report?;
    for line in report.lines().filter(|line| line.contains("Test Case")) {
        eprintln!("{line}");
    }
    assert!(
        report.contains("Executed 12 tests, with 0 failures"),
        "{report}"
    );
    device.delete()
}
