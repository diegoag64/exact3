//! Painted tab roots and URL entry are held to the hostless engine on the simulator.
#[path = "navigation/painted_repairs.rs"]
mod painted_repairs;
use exact_apple_tool::{
    build::{self, Options, Product},
    root,
    simulator::Simulator,
    Result,
};
use exact_engine_api::*;
use exact_engine_interim::Interim;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};
fn prepare_native() -> Result<()> {
    prepare_catalogues(&[
        "exact-apple-session",
        "exact-apple-inputs",
        "exact-apple-transport",
        "exact-apple-images",
    ])
}
fn prepare_catalogues(packages: &[&str]) -> Result<()> {
    for &package in packages {
        exact_apple_tool::run(
            "cargo",
            &exact_apple_tool::strings(&[
                "rustc",
                "--locked",
                "-p",
                package,
                "--release",
                "--lib",
                "--target",
                "aarch64-apple-ios-sim",
                "--crate-type",
                "staticlib",
                "--target-dir",
                "target/skelios/rust-native",
                "--config",
                "apple/tool/release.toml",
                "--config",
                "build.rustflags=['--cfg','exact_typography','--cfg','exact_native']",
            ]),
        )?;
    }
    Ok(())
}
struct Measure;
impl Platform for Measure {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        Metrics {
            width: (text.len() as f32 * size).min(width),
            height: size,
            baseline: size,
        }
    }
}
fn source(name: &str, paint: &str, cover: bool, inner: bool) -> PathBuf {
    source_with(
        include_str!("navigation/tabbed.contract"),
        name,
        paint,
        cover,
        inner,
    )
}

fn source_with(template: &str, name: &str, paint: &str, cover: bool, inner: bool) -> PathBuf {
    let dir = root().join("target/aphase1").join(name);
    fs::create_dir_all(&dir).unwrap();
    let mut text = template.to_owned();
    let anchor = if inner {
        "column flex=1 min-height=0 position=\"relative\""
    } else {
        "main display=\"flex\""
    };
    assert_eq!(text.matches(anchor).count(), 1);
    let attributes = paint.to_string();
    text = text.replacen(anchor, &format!("{anchor} {attributes}"), 1);
    if cover {
        assert_eq!(text.matches("main display=\"flex\"").count(), 1);
        text = text.replacen(
            "main display=\"flex\"",
            "main display=\"flex\" viewport-fit=\"cover\"",
            1,
        );
    }
    fs::write(dir.join("app.contract"), text).unwrap();
    fs::copy(root().join("apps/hello/app.json"), dir.join("app.json")).unwrap();
    dir.join("app.contract")
}
fn oracle(source: &Path, cold: &str, steps: &[Value]) -> Vec<Value> {
    // A nonpainting probe reads the router value through the engine, including its selected tab.
    let probe=fs::read_to_string(source).unwrap()+"      text top(nav).name testId=\"oracle-top\" display=\"none\"\n      text nav.tab testId=\"oracle-tab\" display=\"none\"\n";
    let plan = contract::compile_path_source(source, &probe)
        .unwrap()
        .encode();
    let mut engine = Interim::from_plan(
        &plan,
        1,
        Box::new(Measure),
        Viewport {
            width: 390.,
            height: 844.,
            font: 17.,
        },
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    engine.open(cold).unwrap();
    let mut rows = vec![];

    for step in std::iter::once(&Value::Null).chain(steps) {
        if let Some(url) = step["open"].as_str() {
            engine.open(url).unwrap();
        }
        if let Some(name) = step["press"].as_str() {
            let id = match name {
                "First" => "tab-first".into(),
                "Second" => "tab-second".into(),
                _ => {
                    let (screen, action) = name.split_once(' ').expect("screen and control");
                    format!("{screen}-{action}")
                }
            };
            let Answered::Node(Some(node)) = engine
                .sync(Question::Find {
                    test_id: id.clone(),
                })
                .unwrap()
            else {
                panic!("missing {id}")
            };
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let mut read = |id: &str| {
            let Answered::Node(Some(node)) =
                engine.sync(Question::Find { test_id: id.into() }).unwrap()
            else {
                panic!("missing probe {id}")
            };
            let Answered::Texts(texts) = engine.sync(Question::Text { node }).unwrap() else {
                panic!("probe text")
            };
            texts
        };
        let texts = read("oracle-top");
        let selected = if read("oracle-tab") == ["second"] {
            "Second"
        } else {
            "First"
        };
        rows.push(json!({"texts":texts, "selected":selected}));
    }
    rows
}
fn walk(
    device: &mut Simulator,
    product: &Product,
    cold: &str,
    steps: &[Value],
    seed: &str,
) -> Result<Value> {
    walk_capturing(device, product, cold, steps, seed, |_| true)
}

fn walk_capturing(
    device: &mut Simulator,
    product: &Product,
    cold: &str,
    steps: &[Value],
    seed: &str,
    capture_state: impl Fn(usize) -> bool,
) -> Result<Value> {
    fs::write(
        product.bundle.join("walk.json"),
        serde_json::to_vec(steps).unwrap(),
    )
    .unwrap();
    exact_apple_tool::run(
        "/usr/bin/codesign",
        &exact_apple_tool::strings(&["--force", "--sign", "-", product.bundle.to_str().unwrap()]),
    )?;
    device.install(product)?;
    let capture = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!("phase-{capture}.json");
    let pid = device.start(
        product,
        &[
            "--tree",
            &name,
            "--navigation-walk",
            "walk.json",
            "--url",
            cold,
            "--applier-seed",
            seed,
        ],
    )?;
    let documents = device.documents(product)?;
    let mut shots = Vec::new();
    let mut record = Value::Null;
    for index in 0..=steps.len() {
        let checkpoint = format!("{name}.{index}");
        let final_state = index == steps.len();
        record = device.tree_in(
            &documents,
            if final_state { &name } else { &checkpoint },
            pid,
        )?;
        let states = record["walk"].as_array().unwrap();
        assert_eq!(states.len(), index + 1, "checkpoint {checkpoint}: {record}");
        let state = &states[index];
        let expected_refusal = index
            .checked_sub(1)
            .and_then(|i| steps[i]["expect-refusal"].as_str());
        let refusal = state["refusal"]
            .as_str()
            .expect("checkpoint refusal record");
        if !expected_refusal.map_or(refusal.is_empty(), |expected| refusal.contains(expected)) {
            return Err(format!("checkpoint {checkpoint}: {}", state["refusal"]).into());
        }
        if capture_state(index) {
            shots.push((
                index,
                device.screenshot(&format!("phase-{capture}-{index}.png"))?,
            ));
        }
        if !final_state {
            fs::write(documents.join(format!("{checkpoint}.advance")), b"").unwrap();
        }
    }
    let scale = record["scale"].as_f64().unwrap();
    for (state, shot) in shots {
        read_presented_pixels(&shot, scale, &mut record["walk"][state]);
    }
    fs::write(
        root().join("target/skelios/evidence").join(name),
        serde_json::to_vec_pretty(&record).unwrap(),
    )
    .unwrap();
    device.stop(pid)?;
    Ok(record)
}

fn read_presented_pixels(shot: &Path, scale: f64, state: &mut Value) {
    let image = Screenshot::open(shot);
    state["screenshot"] = json!(shot);
    for label in state["labels"].as_array_mut().unwrap() {
        let raw = label["frame"].as_array().unwrap();
        let frame = [0, 1, 2, 3].map(|i| raw[i].as_f64().unwrap());
        let [x, y, width, height] = frame;
        let x0 = ((x * scale).max(0.) as usize).min(image.width - 1);
        let y0 = ((y * scale).max(0.) as usize).min(image.height - 1);
        let x1 = (((x + width) * scale).ceil().max(0.) as usize).min(image.width);
        let y1 = (((y + height) * scale).ceil().max(0.) as usize).min(image.height);
        let background = image.pixel(x1.saturating_sub(2).max(x0), (y0 + 2).min(image.height - 1));
        let mut ink = 0;
        if label["shown"] == true && width > 0. && height > 0. {
            for y in y0..y1 {
                for x in x0..x1 {
                    if image
                        .pixel(x, y)
                        .into_iter()
                        .zip(background)
                        .any(|(a, b)| a.abs_diff(b) > 70)
                    {
                        ink += 1;
                    }
                }
            }
        }
        label["ink"] = json!(ink);
        label["presentedInk"] = json!(ink);
        label["presentedRGB"] = json!(background);
    }
}

struct Screenshot {
    pixels: Vec<u8>,
    width: usize,
    height: usize,
    channels: usize,
}

impl Screenshot {
    fn open(path: &Path) -> Self {
        let decoder = png::Decoder::new(std::io::BufReader::new(fs::File::open(path).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut pixels).unwrap();
        let channels = match info.color_type {
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            _ => panic!("RGB screenshot"),
        };
        Self {
            pixels,
            width: info.width as usize,
            height: info.height as usize,
            channels,
        }
    }
    fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        assert!(x < self.width && y < self.height);
        let i = (y * self.width + x) * self.channels;
        self.pixels[i..i + 3].try_into().unwrap()
    }
}

#[derive(Debug)]
struct Finding {
    state: usize,
    assertion: &'static str,
    detail: String,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            formatter,
            "state {} {} {}",
            self.state, self.assertion, self.detail
        )
    }
}

fn compare(row: &Value, expected: &[Value]) -> Vec<Finding> {
    let mut failures = vec![];
    let rows = row["walk"].as_array().expect("walk records");
    if rows.len() != expected.len() {
        failures.push(Finding {
            state: rows.len(),
            assertion: "state-count",
            detail: format!("{} states instead of {}", rows.len(), expected.len()),
        });
    }
    for (i, (actual, expected)) in rows.iter().zip(expected).enumerate() {
        let mut fail = |assertion, detail| {
            failures.push(Finding {
                state: i,
                assertion,
                detail,
            })
        };
        let labels = actual["labels"].as_array().unwrap();
        let mut texts: Vec<_> = labels
            .iter()
            .filter(|l| {
                ["first", "second", "detail"].contains(&l["text"].as_str().unwrap_or(""))
                    && l["shown"] == true
                    && l["ink"].as_u64().unwrap() > 0
            })
            .map(|l| l["text"].clone())
            .collect();
        texts.sort_by_key(Value::to_string);
        if json!(texts) != expected["texts"] {
            fail(
                "content",
                format!("{texts:?} expected {}", expected["texts"]),
            );
        }
        let selected: Vec<_> = labels
            .iter()
            .filter(|l| l["selected"] == true)
            .map(|l| l["text"].clone())
            .collect();
        if selected != vec![expected["selected"].clone()] {
            fail(
                "selected",
                format!("{selected:?} expected {}", expected["selected"]),
            );
        }
        if let Some(queries) = actual["queries"].as_object() {
            let mut texts: Vec<_> = queries
                .values()
                .flat_map(|v| v.as_array().unwrap().iter().cloned())
                .collect();
            texts.sort_by_key(Value::to_string);
            if json!(texts) != expected["texts"] {
                fail(
                    "observed-texts",
                    format!("{texts:?} expected {}", expected["texts"]),
                );
            }
        }
        for name in expected["texts"].as_array().unwrap() {
            let label = labels
                .iter()
                .find(|l| l["text"] == *name && l["shown"] == true);
            if let Some(label) = label {
                if let (Some(wanted), Some(actual)) =
                    (expected.get("paint"), label.get("presentedRGB"))
                {
                    let wanted = wanted.as_array().unwrap();
                    let actual = actual.as_array().unwrap();
                    if wanted
                        .iter()
                        .zip(actual)
                        .any(|(a, b)| a.as_i64().unwrap().abs_diff(b.as_i64().unwrap()) > 20)
                    {
                        fail("root-paint", format!("{actual:?} expected {wanted:?}"));
                    }
                }
            }
        }
        if actual["refusal"] != "" {
            fail("refusal", actual["refusal"].to_string());
        }
    }
    failures
}
#[test]
#[ignore = "compares seven painted tab layouts in both publications and appearances"]
fn painted_tab_roots_match_the_hostless_engine() -> Result<()> {
    prepare_native()?;
    let mut device = Simulator::named(&format!("phase-paint-{}", std::process::id()))?;
    let variants = [
        ("plain", ["transparent"; 2], false, false),
        ("paint", ["#e7f1ff", "#29394d"], false, false),
        ("cover", ["transparent"; 2], true, false),
        ("both", ["#e7f1ff", "#29394d"], true, false),
        ("inner", ["#dbebff", "#372f61"], false, true),
        ("inner-cover", ["#dbebff", "#372f61"], true, true),
        ("golden", ["#ffe0aa", "#4d371a"], false, false),
    ];
    let changed = ["#f2cced", "#31445d"];
    let steps = [
        json!({"press":"first inside"}),
        json!({"press":"first paint"}),
        json!({"press":"first inside"}),
        json!({"press":"Second"}),
    ];
    let mut failures = Vec::new();
    for (name, fill, cover, inner) in variants {
        let paint = format!(
            "background-color=(painted ? \"light-dark({},{})\" : \"light-dark({},{})\") color=\"light-dark(#182533,#f7f4fa)\"",
            changed[0], changed[1], fill[0], fill[1]
        );
        let source = source_with(
            include_str!("navigation/painted_tabs.contract"),
            name,
            &paint,
            cover,
            inner,
        );
        let oracle = oracle(&source, "/", &steps);
        for development in [true, false] {
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                &format!("phase-matrix-{name}"),
                &source,
            )?;
            for (scheme, style) in ["light", "dark"].into_iter().enumerate() {
                set_appearance(&device, style)?;
                let row = walk(&mut device, &product, "/", &steps, "")?;
                let states = row["walk"].as_array().unwrap();
                let first_frame = &states[0]["stack"]["frame"];
                let mut expected = oracle.clone();
                for (i, state) in states.iter().enumerate() {
                    let fill = if i >= 2 {
                        changed[scheme]
                    } else {
                        fill[scheme]
                    };
                    let visible = fill != "transparent";
                    let stack = &state["stack"];
                    let expected_parent = if visible { "SceneBox" } else { "SessionView" };
                    let label = format!("Count: {}", [0, 1, 1, 2, 2][i]);
                    let count = state["labels"].as_array().unwrap().iter().find(|v| {
                        v["text"] == label
                            && v["shown"] == true
                            && v["ink"].as_u64().unwrap_or(0) > 0
                    });
                    let context = format!("{name} {style} development={development} state {i}");
                    if stack["parent"] != expected_parent
                        || &stack["frame"] != first_frame
                        || stack["frame"][2] != row["contentArea"][2]
                        || stack["frame"][3].as_f64().unwrap_or(0.)
                            < row["contentArea"][3].as_f64().unwrap()
                        || stack["backing"] != u64::from(!visible)
                    {
                        failures.push(format!("{context} native parent/frame/backing {stack}, expected {expected_parent}"));
                    }
                    if let Some(count) = count {
                        let frame = count["frame"].as_array().unwrap();
                        let at = [
                            frame[0].as_f64().unwrap() + 8.,
                            frame[1].as_f64().unwrap() + frame[3].as_f64().unwrap() + 8.,
                        ];
                        let shot =
                            Screenshot::open(Path::new(state["screenshot"].as_str().unwrap()));
                        let scale = row["scale"].as_f64().unwrap();
                        let rgb = shot.pixel((at[0] * scale) as usize, (at[1] * scale) as usize);
                        if !rgb
                            .into_iter()
                            .zip([26, 171, 113])
                            .all(|(a, b)| a.abs_diff(b) <= 20)
                        {
                            failures.push(format!("{context} contrasting inside paint {rgb:?}"));
                        }
                    } else {
                        failures.push(format!("{context} missing presented {label}"));
                    }
                    if visible {
                        expected[i]["paint"] = json!([1, 3, 5].map(|start| u8::from_str_radix(
                            &fill[start..start + 2],
                            16
                        )
                        .unwrap()));
                    }
                    if development && (1..=3).contains(&i) {
                        let reads = state["work"]["root-ancestors"].as_u64().unwrap_or(0);
                        let moves = state["work"]["navigation-insert"].as_u64().unwrap_or(0);
                        let changes_paint = i == 2;
                        let expected_moves =
                            u64::from(changes_paint && states[0]["stack"]["backing"] == 1);
                        let expected_reads = 4 * u64::from(changes_paint);
                        if (reads, moves) != (expected_reads, expected_moves) {
                            failures.push(format!("{context} ancestry reads/moves {reads}/{moves}, expected {expected_reads}/{expected_moves}"));
                        }
                    }
                }
                let errors = compare(&row, &expected);
                eprintln!(
                    "{name} {style} development={development}: {} comparison failures",
                    errors.len()
                );
                failures.extend(
                    errors
                        .into_iter()
                        .map(|e| format!("{name} {style} development={development}: {e}")),
                );
                if development && style == "light" && (name == "both" || name == "golden") {
                    let (seed, reason) = if name == "golden" {
                        ("root-paint-dropped", "root-paint")
                    } else {
                        ("root-paint-in-front", "content")
                    };
                    let seeded = walk(&mut device, &product, "/", &[], seed)?;
                    assert_eq!(
                        seeded["walk"][0]["stack"]["backing"],
                        states[0]["stack"]["backing"]
                    );
                    let refused = compare(&seeded, &expected[..1]);
                    assert!(
                        refused.iter().any(|f| f.assertion == reason),
                        "{seed}: {refused:?}"
                    );
                    eprintln!("{seed}: refused for {reason} with the same transparent backing");
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    device.delete()
}

fn set_appearance(device: &Simulator, style: &str) -> Result<()> {
    exact_apple_tool::sdk_tool(
        "xcrun",
        &exact_apple_tool::strings(&["simctl", "ui", &device.id, "appearance", style]),
    )?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Checkpoint {
    flavour: String,
    from: String,
    to: String,
    state: usize,
    assertion: String,
}

fn finish(case: &str, failures: &[Checkpoint]) {
    let mut observed = failures.to_vec();
    observed.sort();
    assert!(observed.is_empty(), "{case}: {observed:#?}");
    eprintln!("{case}: {} mismatches", observed.len());
}

#[test]
#[ignore = "compares three cold URLs and six live ordered pairs on an owned simulator"]
fn live_and_cold_tab_urls_match_the_hostless_engine() -> Result<()> {
    prepare_catalogues(&["exact-apple-session", "exact-apple-inputs"])?;
    let source = source("urls", "", false, false);
    let mut device = Simulator::named(&format!("phase-url-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        let mut failures = vec![];
        for development in [true, false] {
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                "phase-urls",
                &source,
            )?;
            for cold in ["/", "/second", "/detail"] {
                let targets = ["/", "/second", "/detail"]
                    .into_iter()
                    .filter(|u| *u != cold);
                for target in std::iter::once(None).chain(targets.map(Some)) {
                    let steps: Vec<_> = target.map(|u| json!({"open":u})).into_iter().collect();
                    let target = target.unwrap_or(cold);
                    let expected = oracle(&source, cold, &steps);
                    let row = walk(&mut device, &product, cold, &steps, "")?;
                    let errors = compare(&row, &expected);
                    eprintln!(
                        "{cold} -> {target} development={development}: {} failures",
                        errors.len()
                    );
                    for error in errors {
                        let flavour = if development {
                            "development"
                        } else {
                            "release"
                        };
                        eprintln!("{flavour} {cold} -> {target}: {error}");
                        failures.push(Checkpoint {
                            flavour: flavour.into(),
                            from: cold.into(),
                            to: target.into(),
                            state: error.state,
                            assertion: error.assertion.into(),
                        });
                    }
                }
            }
        }
        finish("live-url-first", &failures);
        select_tabs_without_native_hints(&mut device)?;
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}

fn select_tabs_without_native_hints(device: &mut Simulator) -> Result<()> {
    let source = source_with(
        include_str!("navigation/tab_roots.contract"),
        "tab-roots",
        "",
        false,
        false,
    );
    let steps = [json!({"open":"/second"}), json!({"open":"/"})];
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "phase-tab-roots",
            &source,
        )?;
        let result = walk(device, &product, "/", &steps, "")?;
        let visible: Vec<_> = result["walk"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                row["labels"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|label| {
                        let text = label["text"].as_str()?;
                        (label["shown"] == true && ["first", "second"].contains(&text))
                            .then_some(text)
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(
            visible,
            [vec!["first"], vec!["second"], vec!["first"]],
            "development={development}"
        );
    }
    eprintln!("tab roots without hints: 6/6 presented checkpoints");
    Ok(())
}

fn root_chrome(row: &Value, frame: &Value) -> Result<()> {
    let stack = &row["stack"];
    if stack["barHidden"] != true || &stack["contentFrame"] != frame || !frame.is_array() {
        return Err(format!(
            "root chrome or content frame differs: hidden={}, frame={}, expected {frame}",
            stack["barHidden"], stack["contentFrame"]
        )
        .into());
    }
    Ok(())
}

#[test]
#[ignore = "reads navigation bars and content frames in both simulator publications"]
fn auto_chrome_matches_at_each_tab_root() -> Result<()> {
    let source = source_with(
        include_str!("../../../scene/tests/navigation/auto_tab_roots.contract"),
        "auto-tab-roots",
        "",
        false,
        false,
    );
    let plan = contract::compile_path(&source).unwrap();
    let catalogue = if exact_apple_tool::selection::native(&plan, "Image") {
        "exact-apple-images"
    } else {
        "exact-apple-session"
    };
    prepare_catalogues(&[catalogue])?;
    let mut device = Simulator::named(&format!("phase-auto-{}", std::process::id()))?;
    let mut findings = Vec::new();
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "phase-auto-tab-roots",
            &source,
        )?;
        let live = walk_capturing(
            &mut device,
            &product,
            "/",
            &[json!({"open":"/second"})],
            "",
            |_| false,
        )?;
        let cold = walk_capturing(&mut device, &product, "/second", &[], "", |_| false)?;
        let frame = &live["walk"][0]["stack"]["contentFrame"];
        for row in [&live["walk"][0], &live["walk"][1], &cold["walk"][0]] {
            if let Err(why) = root_chrome(row, frame) {
                findings.push(format!("development={development}: {why}"));
            }
        }
        if development {
            let seed = walk_capturing(&mut device, &product, "/", &[], "chrome-bar", |_| false)?;
            let why = root_chrome(&seed["walk"][0], frame).expect_err("chrome-bar seed");
            assert!(why.to_string().contains("root chrome"), "{why}");
            eprintln!("chrome-bar seed refused: {why}");
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    eprintln!("auto chrome: 6/6 presented checkpoints");
    device.delete()
}

fn check_dialog(row: &Value, expected: [bool; 5]) -> Result<()> {
    let states = row["walk"].as_array().unwrap();
    let actual: Vec<_> = states
        .iter()
        .map(|state| state["modal"].as_bool().expect("UIKit modal observation"))
        .collect();
    if actual != expected {
        return Err(format!("UIKit modal states {actual:?}, expected {expected:?}").into());
    }
    let departed = states[3]["dialogCoverage"].as_array().unwrap();
    if departed.len() != 3
        || departed
            .iter()
            .filter(|dialog| dialog["inert"] == true && dialog["controller"] == false)
            .count()
            != 2
    {
        return Err(
            format!("the departed visit's dialog must remain in the scene: {departed:?}").into(),
        );
    }
    Ok(())
}

#[test]
#[ignore = "reads visit and session sheet presentation during live tab navigation"]
fn visit_dialog_follows_its_tab_and_session_dialog_stays_presented() -> Result<()> {
    prepare_catalogues(&["exact-apple-session"])?;
    let source = source_with(
        include_str!("navigation/visit_dialog.contract"),
        "visit-dialog",
        "",
        false,
        false,
    );
    let mut device = Simulator::named(&format!("phase-dialog-{}", std::process::id()))?;
    let mut findings = Vec::new();
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "phase-visit-dialog",
            &source,
        )?;
        for (control, stays, alert) in [
            ("Open visit sheet", false, false),
            ("Open visit alert", false, true),
            ("Open session sheet", true, false),
        ] {
            let steps = [
                json!({"press":control}),
                json!({"open":"/#invalid", "expect-refusal":"fragment"}),
                json!({"open":"/second"}),
                json!({"open":"/"}),
            ];
            let expected = [false, true, true, stays, stays];
            let actual = walk_capturing(&mut device, &product, "/", &steps, "", |_| false)?;
            assert_eq!(actual["walk"][1]["alert"], alert, "{control}");
            if let Err(why) = check_dialog(&actual, expected) {
                findings.push(format!("development={development}, {control}: {why}"));
            }
            if development && control == "Open visit sheet" {
                let seed = walk_capturing(
                    &mut device,
                    &product,
                    "/",
                    &steps,
                    "keeps-inactive-dialog",
                    |_| false,
                )?;
                let why = check_dialog(&seed, expected).expect_err("keeps-inactive-dialog seed");
                assert!(
                    why.to_string().contains("[false, true, true, true, true]"),
                    "{why}"
                );
                eprintln!("keeps-inactive-dialog refused: {why}");
            }
        }
        let cold = walk_capturing(&mut device, &product, "/second/detail", &[], "", |_| false)?;
        let first = &cold["walk"][0];
        let shown: Vec<_> = first["labels"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| {
                let text = row["text"].as_str()?;
                (row["shown"] == true && ["first", "second", "secondDetail"].contains(&text))
                    .then_some(text)
            })
            .collect();
        assert_eq!(shown, ["secondDetail"], "development={development}");
        assert_eq!(
            first["stack"]["entryBackings"].as_array().map(Vec::len),
            Some(2)
        );
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    eprintln!("visit and session dialogs: 30/30 presented checkpoints; cold second detail: 2/2");
    device.delete()
}

fn check_sibling_hits(walk: &Value) -> Result<()> {
    let states = walk["walk"].as_array().unwrap();
    let hits: Vec<_> = states
        .iter()
        .map(|state| state["hits"]["Route"].as_str())
        .collect();
    let expected = [Some("Route"), Some("Route"), Some("Sibling"), Some("Route")];
    if hits != expected {
        return Err(format!("outlet sibling hit order {hits:?}, expected {expected:?}").into());
    }
    assert!(
        states[0]["stack"]["navigationFrame"].is_array(),
        "navigation view is absent"
    );
    for state in &states[1..] {
        assert_eq!(
            state["stack"]["navigationFrame"],
            states[0]["stack"]["navigationFrame"]
        );
        assert_eq!(state["work"]["navigation-insert"].as_u64().unwrap_or(0), 0);
        assert_eq!(state["work"]["navigation-remove"].as_u64().unwrap_or(0), 0);
    }
    Ok(())
}

#[test]
#[ignore = "checks hit order around a stationary navigation view on UIKit"]
fn two_sibling_reorders_preserve_a_stationary_navigation_view() -> Result<()> {
    prepare_catalogues(&["exact-apple-session"])?;
    let source = source_with(
        include_str!("navigation/stationary_siblings.contract"),
        "stationary-siblings",
        "",
        false,
        false,
    );
    let mut device = Simulator::named(&format!("phase-siblings-{}", std::process::id()))?;
    let steps = [
        json!({"press":"Move"}),
        json!({"press":"Move"}),
        json!({"press":"Move"}),
    ];
    let mut findings = Vec::new();
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "phase-stationary-siblings",
            &source,
        )?;
        let row = walk_capturing(&mut device, &product, "/", &steps, "", |_| false)?;
        if let Err(why) = check_sibling_hits(&row) {
            findings.push(format!("development={development}: {why}"));
        }
        if development {
            let seed = walk_capturing(
                &mut device,
                &product,
                "/",
                &steps,
                "skips-sibling-outlet-order",
                |_| false,
            )?;
            let why = check_sibling_hits(&seed).expect_err("stationary outlet seed");
            assert!(
                why.to_string().contains("outlet sibling hit order"),
                "{why}"
            );
            eprintln!("skips-sibling-outlet-order refused: {why}");
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    eprintln!("stationary siblings: 8/8 presented checkpoints");
    device.delete()
}

#[test]
#[ignore = "compiles development and release route-free viewport products with the iOS SDK"]
fn route_free_viewport_products_compile() -> Result<()> {
    prepare_catalogues(&["exact-apple-session"])?;
    let source = source_with(
        include_str!("navigation/route_free_viewport.contract"),
        "route-free-viewport",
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
            "phase-route-free-viewport",
            &source,
        )?;
        assert!(product.executable.is_file());
    }
    eprintln!("route-free viewport: 2/2 products compile");
    Ok(())
}

fn law_source(tabs: usize, screens: usize) -> PathBuf {
    let dir = root().join(format!("target/aphase1/law-{tabs}-{screens}"));
    fs::create_dir_all(&dir).unwrap();
    let mut text = String::from("routes nav\n");
    for tab in 0..tabs {
        text += &format!(
            "  tab t{tab} \"{}\"\n",
            if tab == 0 {
                "/".to_string()
            } else {
                format!("/t{tab}")
            }
        );
        for screen in 1..screens {
            text += &format!(
                "{}d{tab}_{screen} \"/t{tab}/d{screen}\"\n",
                "  ".repeat(screen + 1)
            );
        }
    }
    let fixture = include_str!("navigation/tabbed.contract");
    let component = fixture.split_once("component App").unwrap().1;
    text += &format!("component App{component}");
    for (from, to) in [
        ("panel-first", "panel-t0"),
        ("panel-second", "panel-t1"),
        ("nav.tab == \"first\"", "nav.tab == \"t0\""),
        ("nav.tab == \"second\"", "nav.tab == \"t1\""),
        ("pick(\"first\")", "pick(\"t0\")"),
        ("pick(\"second\")", "pick(\"t1\")"),
    ] {
        assert_eq!(text.matches(from).count(), 1, "tab fixture anchor {from}");
        text = text.replacen(from, to, 1);
    }
    fs::write(dir.join("app.contract"), text).unwrap();
    fs::copy(root().join("apps/hello/app.json"), dir.join("app.json")).unwrap();
    dir.join("app.contract")
}
fn counts(row: &Value) -> [u64; 4] {
    let work = |name| row["work"][name].as_u64().unwrap_or(0);
    [
        work("parented") + work("navigation-insert") + work("navigation-stack") + work("ordered"),
        work("removed") + work("navigation-remove"),
        work("visibility"),
        work("created") + work("framed") + work("gates") + work("updated") + work("chrome"),
    ]
}

fn work_misses(counts: [u64; 4], depth: usize) -> Vec<&'static str> {
    let s = depth as u64;
    [
        "parenting-bound",
        "retirement-bound",
        "visibility-bound",
        "update-bound",
    ]
    .into_iter()
    .zip(
        counts
            .into_iter()
            .zip([16 * s + 16, 2 * s, 8 * s + 4, 6 * s + 8]),
    )
    .filter_map(|(name, (count, limit))| (count > limit).then_some(name))
    .collect()
}

#[test]
#[ignore = "counts UIKit work across retained tab sizes and compares development and release screens"]
fn tab_selection_touches_only_the_departed_and_entered_tabs() -> Result<()> {
    prepare_catalogues(&["exact-apple-inputs"])?;
    let mut device = Simulator::named(&format!("phase-law-{}", std::process::id()))?;
    let mut failures = Vec::new();
    let mut readings = Vec::new();
    let mut two_tabs = std::collections::BTreeMap::new();
    let mut accepted = 0;
    for (tabs, depth) in [(2, 1), (8, 1), (2, 8), (8, 8)] {
        let source = law_source(tabs, depth);
        let url = |tab| {
            if tab == 0 {
                "/".into()
            } else {
                format!("/t{tab}")
            }
        };
        let top = |tab| {
            if depth == 1 {
                url(tab)
            } else {
                format!("/t{tab}/d{}", depth - 1)
            }
        };
        let mut steps = Vec::new();
        let mut ready = Vec::new();
        for tab in 0..tabs {
            if tab != 0 {
                steps.push(json!({"open":url(tab)}));
            }
            for screen in 1..depth {
                steps.push(json!({"open":format!("/t{tab}/d{screen}")}));
            }
            ready.push(steps.len());
        }
        steps.extend([json!({"press":"First"}), json!({"press":"Second"})]);
        for development in [true, false] {
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                "phase-law",
                &source,
            )?;
            let flavour = if development {
                "development"
            } else {
                "release"
            };
            let seeds = if development {
                &["", "tab-visits-all"][..]
            } else {
                &[""]
            };
            for seed in seeds {
                let row = walk_capturing(&mut device, &product, "/", &steps, seed, |state| {
                    state >= steps.len() - 1
                })?;
                let states = row["walk"].as_array().unwrap();
                assert_eq!(
                    states.len(),
                    steps.len() + 1,
                    "every generated input was accepted"
                );
                accepted += steps.len();
                for &state in &ready {
                    assert_eq!(
                        states[state]["stack"]["entryBackings"]
                            .as_array()
                            .map(Vec::len),
                        Some(depth),
                        "{flavour} T={tabs} S={depth}: warm state {state}"
                    );
                }
                let last = steps.len();
                for (state, from, to, button) in
                    [(last - 1, tabs - 1, 0, "First"), (last, 0, 1, "Second")]
                {
                    let checkpoint = |assertion: &str| Checkpoint {
                        flavour: flavour.into(),
                        from: top(from),
                        to: top(to),
                        state,
                        assertion: assertion.into(),
                    };
                    let label = if depth == 1 {
                        format!("t{to}")
                    } else {
                        format!("d{to}_{}", depth - 1)
                    };
                    let labels = states[state]["labels"].as_array().unwrap();
                    let shown: Vec<_> = labels
                        .iter()
                        .filter_map(|v| {
                            let text = v["text"].as_str()?;
                            (matches!(text.as_bytes(), [b't' | b'd', b'0'..=b'9', ..])
                                && v["shown"] == true
                                && v["ink"].as_u64().unwrap_or(0) > 0)
                                .then_some(text)
                        })
                        .collect();
                    if shown != [label.as_str()] {
                        failures.push(checkpoint("presented-screen"));
                    }
                    if !labels
                        .iter()
                        .any(|v| v["text"] == button && v["selected"] == true)
                    {
                        failures.push(checkpoint("selected-tab"));
                    }
                    if !development {
                        continue;
                    }
                    let measured = counts(&states[state]);
                    let misses = work_misses(measured, depth);
                    let ms = &states[state]["milliseconds"];
                    readings.push(json!({"tabs":tabs,"depth":depth,"state":state,"seed":seed,"counts":measured,"ms":ms,"misses":misses}));
                    eprintln!("law T={tabs} S={depth}, {from}->{to}, seed={seed:?}: {measured:?}, {ms} ms; {misses:?}");
                    if seed.is_empty() {
                        failures.extend(misses.into_iter().map(checkpoint));
                        if state == last && tabs == 2 {
                            two_tabs.insert(depth, measured);
                        }
                        if state == last && tabs == 8 && measured != two_tabs[&depth] {
                            failures.push(checkpoint("retained-tab-work"));
                        }
                    } else {
                        assert!(
                            misses.contains(&"update-bound"),
                            "all-tabs update seed escaped T={tabs} S={depth}: {measured:?}"
                        );
                    }
                }
            }
        }
    }
    assert_eq!(accepted, 282);
    eprintln!("tab-selection-law: {accepted} accepted inputs");
    fs::write(
        root().join("target/aphase1/law.json"),
        serde_json::to_vec_pretty(&readings).unwrap(),
    )
    .unwrap();
    let deleted = device.delete();
    finish("tab-selection-law", &failures);
    deleted
}
#[test]
fn fixture_oracle_accepts_every_declared_navigation_state() {
    let source = source("oracle", "", false, false);
    for (url, text, tab) in [
        ("/", "first", "First"),
        ("/second", "second", "Second"),
        ("/detail", "detail", "First"),
    ] {
        assert_eq!(
            oracle(&source, url, &[]),
            vec![json!({"texts":[text],"selected":tab})]
        );
    }
}
#[test]
fn cost_fixtures_accept_every_generated_route() {
    let mut accepted = 0;
    for (tabs, screens) in [(2, 1), (8, 1), (2, 8), (8, 8)] {
        let source = law_source(tabs, screens);
        for tab in 0..tabs {
            let url = if screens == 1 {
                if tab == 0 {
                    "/".to_string()
                } else {
                    format!("/t{tab}")
                }
            } else {
                format!("/t{tab}/d{}", screens - 1)
            };
            let expected = if screens == 1 {
                format!("t{tab}")
            } else {
                format!("d{tab}_{}", screens - 1)
            };
            let rows = oracle(&source, &url, &[]);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["texts"], json!([expected]), "{url}");
            accepted += 1;
        }
    }
    assert_eq!(accepted, 20);
}
