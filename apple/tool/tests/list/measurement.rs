//! UIKit measurement counts and exact metrics on ordinary app publications.
use exact_apple_tool::{
    build::{self, Options, Product},
    root,
    simulator::Simulator,
    Result,
};
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const REPORT: &str = "text-measurement.json";
const FIXTURES: &str = "apple/tool/tests/list/measurement";

fn run_probe_child(child: &mut Command) -> Result<()> {
    let output = child
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| error.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success()
        || !stdout
            .lines()
            .any(|line| line.starts_with("test result: ok. 1 passed;"))
    {
        return Err(
            format!("UIKit measurement probe expected one passing child test: {stdout}").into(),
        );
    }
    print!("{stdout}");
    Ok(())
}

#[test]
fn measurement_child_refuses_an_empty_filter() {
    let result = run_probe_child(Command::new(std::env::current_exe().unwrap()).args([
        "--ignored",
        "--exact",
        "missing_measurement_probe",
    ]));
    let error = result.unwrap_err().to_string();
    assert!(
        error.contains("expected one passing child test") && error.contains("running 0 tests"),
        "{error}"
    );
}

#[test]
fn measurement_shim_preserves_inherited_xcrun() -> Result<()> {
    let directory =
        build::product_directory("measurement-wrapper").join(std::process::id().to_string());
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let wrapper = directory.join("xcrun");
    fs::write(
        &wrapper,
        r#"#!/bin/sh
if [ "$1" = simctl ]; then
    echo "simulator reservation refused" >&2
    exit 125
fi
exec /usr/bin/xcrun "$@"
"#,
    )
    .map_err(|e| e.to_string())?;
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    let mut shim = Command::new("python3");
    shim.arg(root().join(FIXTURES).join("xcrun.py"))
        .env("EXACT_TEXT_MEASUREMENT_TOOL_PATH", &directory);
    let refused = shim.args(["simctl", "list", "runtimes"]).output();
    let compiler = Command::new("python3")
        .arg(root().join(FIXTURES).join("xcrun.py"))
        .args(["--find", "swiftc"])
        .env("EXACT_TEXT_MEASUREMENT_TOOL_PATH", &directory)
        .output();
    fs::remove_dir_all(&directory).map_err(|e| e.to_string())?;
    let refused = refused.map_err(|e| e.to_string())?;
    assert_eq!(refused.status.code(), Some(125), "{refused:?}");
    assert_eq!(refused.stderr, b"simulator reservation refused\n");
    let compiler = compiler.map_err(|e| e.to_string())?;
    assert!(compiler.status.success(), "{compiler:?}");
    Ok(())
}

#[test]
#[ignore = "compares UIKit's actual sizing in development and release simulator apps"]
fn styled_measurement_agrees_with_uikit_and_only_sizes_changed_text() -> Result<()> {
    let scratch =
        build::product_directory("text-measurement-probe").join(std::process::id().to_string());
    if std::env::var_os("EXACT_TEXT_MEASUREMENT_FIXTURES").is_none() {
        fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
        let shim = scratch.join("xcrun");
        fs::write(&shim, include_str!("measurement/xcrun.py")).map_err(|e| e.to_string())?;
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        let tool_path = std::env::var_os("PATH").ok_or("PATH must name Xcode's command tools")?;
        let path = std::env::join_paths(
            std::iter::once(scratch.clone()).chain(std::env::split_paths(&tool_path)),
        )
        .map_err(|e| e.to_string())?;
        // Use a sibling of the hourly product directory so the child still
        // reads the catalogue the hourly runner prepared for this test.
        let products = std::env::var_os("EXACT_HOURLY_PRODUCTS")
            .map(PathBuf::from)
            .map(|path| path.with_file_name(format!("measurement-{}", std::process::id())))
            .unwrap_or_else(|| scratch.join("products"));
        let result = run_probe_child(
            Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
                .args([
                    "--ignored",
                    "--exact",
                    "--nocapture",
                    "measurement::styled_measurement_agrees_with_uikit_and_only_sizes_changed_text",
                ])
                .env("PATH", path)
                .env("EXACT_TEXT_MEASUREMENT_TOOL_PATH", tool_path)
                .env("EXACT_TEXT_MEASUREMENT_FIXTURES", root().join(FIXTURES))
                .env("EXACT_HOURLY_PRODUCTS", products)
                .env_remove("EXACT_HOURLY_SHARED_PRODUCTS"),
        );
        let cleanup = fs::remove_dir_all(&scratch).map_err(|e| e.to_string());
        result?;
        cleanup?;
        return Ok(());
    }

    build::prebuild(true)?;
    let mut device = Simulator::named(&format!("text-measurement-{}", std::process::id()))?;
    let result = exercise(&mut device, &scratch);
    let deleted = device.delete();
    result?;
    deleted
}

fn exercise(device: &mut Simulator, scratch: &Path) -> Result<()> {
    let mut failures = Vec::new();
    let mut compared = 0;
    for development in [true, false] {
        let options = Options {
            simulator: true,
            reference: false,
            development,
        };
        for rows in [100, 800] {
            let source = cards(scratch, rows)?;
            let app = format!("text-measurement-list-{rows}");
            let product = build::build_app_from(options, &app, &source)?;
            let mode = if rows == 800 {
                "--text-measurement-list-back"
            } else {
                "--text-measurement-list"
            };
            let row = read(device, &product, mode)?;
            eprintln!("{rows} rows, development={development}: {row}");
            compared += check(&row, &mut failures);
            failures.extend(count_failures(&row));
            if rows == 800
                && row["scrollBack"] != serde_json::json!({"moves": 256, "cards": 512, "calls": 0})
            {
                failures.push(format!("512-card return: {}", row["scrollBack"]));
            }
            if rows == 100 {
                let corpus = read(device, &product, "--text-measurement-corpus")?;
                eprintln!("list corpus, development={development}: {corpus}");
                compared += check(&corpus, &mut failures);
                check_corpus("list", &corpus, &mut failures);
                compared += check_right_to_left(device, &product, &mut failures)?;
            }
        }

        for (app, styled) in [
            ("hello", false),
            ("notes", true),
            ("apple-alerts", true),
            ("apple-appearance", true),
            ("apple-fields", true),
            ("apple-images", false),
            ("apple-list", false),
            ("apple-navigation", true),
            ("apple-tabs", true),
            ("apple-text", true),
            ("apple-vectors", true),
            ("navigation-forms", true),
            ("product-tabs", true),
        ] {
            let product = build::build_app(options, app)?;
            let mode = match app {
                "apple-text" => "--text-measurement-corpus",
                "notes" => "--text-measurement-notes",
                _ => "--startup",
            };
            let row = read(device, &product, mode)?;
            eprintln!("{app}, development={development}: {row}");
            compared += check(&row, &mut failures);
            if (row["liveCompared"]
                .as_u64()
                .expect("no live comparison count")
                > 0)
                != styled
            {
                failures.push(format!(
                    "{app}: expected styled fixture {styled}, got {row}"
                ));
            }
            if app == "apple-text" {
                check_corpus(app, &row, &mut failures);
                compared += check_right_to_left(device, &product, &mut failures)?;
                let two = read(device, &product, "--text-measurement-two")?;
                eprintln!("two sessions, development={development}: {two}");
                compared += check(&two, &mut failures);
                check_corpus("two sessions", &two, &mut failures);
                failures.extend(session_failures(&two));
            }
        }
    }
    // Each mutation runs through the same launched product and checks.
    for seed in [
        "exact-offers",
        "stale-content",
        "wide-reuse",
        "stale-category",
        "stale-language",
        "stale-alignment",
        "appearance-eviction",
        "miss-memory-warning",
        "whole-arena",
        "unbounded-entries",
        "unbounded-bytes",
        "unbounded-styles",
        "duplicate-sizing",
        "session-cache",
    ] {
        std::env::set_var("EXACT_TEXT_MEASUREMENT_SEED", seed);
        let options = Options {
            simulator: true,
            reference: false,
            development: true,
        };
        let product = if matches!(
            seed,
            "unbounded-styles" | "duplicate-sizing" | "session-cache"
        ) {
            build::build_app(options, "apple-text")
        } else {
            build::build_app_from(options, "text-measurement-list-100", &cards(scratch, 100)?)
        };
        std::env::remove_var("EXACT_TEXT_MEASUREMENT_SEED");
        let list_leg = matches!(seed, "exact-offers" | "stale-content");
        let mode = if seed == "session-cache" {
            "--text-measurement-two"
        } else if list_leg {
            "--text-measurement-list"
        } else {
            "--text-measurement-corpus"
        };
        let row = read(device, &product?, mode)?;
        let mut rejections = if list_leg {
            count_failures(&row)
        } else {
            Vec::new()
        };
        if seed == "session-cache" {
            rejections.extend(session_failures(&row));
        } else if !list_leg {
            check_corpus("seeded fixture", &row, &mut rejections);
        }
        assert_eq!(
            row["failures"],
            serde_json::json!([]),
            "seeded product did not run: {row}"
        );
        let diagnostic = match seed {
            "exact-offers" => "enter:",
            "stale-content" => "edit:",
            "wide-reuse" => "corpus differs",
            "stale-category" | "duplicate-sizing" => "Dynamic Type did not remeasure",
            "stale-language" => "typesetting language did not remeasure",
            "stale-alignment" => "natural alignment did not remeasure",
            "appearance-eviction" => "appearance or content size invalidated incorrectly",
            "miss-memory-warning" => "memory warning",
            "whole-arena" => "paragraph fragments",
            "unbounded-entries" => "cache entries",
            "unbounded-bytes" => "metric table allocation",
            "unbounded-styles" => "style cache entries",
            "session-cache" => "second session sized",
            _ => unreachable!(),
        };
        let reason = rejections.iter().find(|reason| reason.contains(diagnostic));
        eprintln!(
            "{seed}: {}",
            reason.map_or("escaped its check", String::as_str)
        );
        if reason.is_none() {
            failures.push(format!("{seed} escaped: {row}"));
        }
    }
    eprintln!("{compared} live or corpus measurements compared");
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

fn session_failures(row: &Value) -> Vec<String> {
    let sessions = row["sessions"].as_array().expect("no two-session reading");
    if sessions.len() != 2
        || sessions
            .iter()
            .any(|s| !matches!(s["compared"].as_u64(), Some(1..)))
    {
        return vec![format!(
            "expected positive comparisons in both sessions: {sessions:?}"
        )];
    }
    let first = &sessions[0];
    let second = &sessions[1];
    let mut failures = Vec::new();
    if !matches!(first["calls"].as_u64(), Some(1..)) || second["calls"] != 0 {
        failures.push(format!(
            "second session sized instead of reusing metrics: {sessions:?}"
        ));
    }
    if !matches!(first["entries"].as_u64(), Some(1..=4096))
        || !matches!(first["bytes"].as_u64(), Some(1..=1_048_576))
        || first["entries"] != second["entries"]
        || first["bytes"] != second["bytes"]
    {
        failures.push(format!(
            "expected both sessions to share one bounded table: {sessions:?}"
        ));
    }
    failures
}

fn check(row: &Value, failures: &mut Vec<String>) -> u64 {
    for failure in row["failures"]
        .as_array()
        .expect("no product failures field")
    {
        failures.push(failure.to_string());
    }
    if row["mismatches"] != 0 {
        failures.push(format!("metrics differ from UIKit: {row}"));
    }
    row["compared"].as_u64().expect("no UIKit comparison count")
}

fn check_right_to_left(
    device: &mut Simulator,
    product: &Product,
    failures: &mut Vec<String>,
) -> Result<u64> {
    let row = read(device, product, "--text-measurement-right-to-left")?;
    let compared = check(&row, failures);
    let corpus = &row["corpus"];
    eprintln!("right-to-left UIKit: {corpus}");
    if corpus["rightToLeftInterface"] != true
        || corpus["cases"] != 1008
        || corpus["differences"]
            .as_array()
            .is_none_or(|xs| !xs.is_empty())
    {
        failures.push(format!("right-to-left corpus differs from UIKit: {corpus}"));
    }
    Ok(compared)
}

fn check_corpus(app: &str, row: &Value, failures: &mut Vec<String>) {
    if row["corpus"]["cases"] != 2526 {
        failures.push(format!("{app}: UIKit corpus did not run"));
    }
    if row["corpus"]["differences"]
        .as_array()
        .is_none_or(|xs| !xs.is_empty())
    {
        failures.push(format!(
            "{app}: corpus differs from UIKit: {}",
            row["corpus"]
        ));
    }
    let dynamic = &row["dynamic"];
    if dynamic["calls"] != serde_json::json!([1, 1, 1, 1])
        || dynamic["differences"] != 0
        || dynamic["metrics"][0] != dynamic["metrics"][2]
        || dynamic["metrics"][1] == dynamic["metrics"][3]
    {
        failures.push(format!("{app}: Dynamic Type did not remeasure: {dynamic}"));
    }
    let cache = &row["cache"];
    for (field, label) in [
        ("language", "typesetting language"),
        ("alignment", "natural alignment"),
    ] {
        if cache[field] != serde_json::json!([1, 1]) {
            failures.push(format!(
                "{app}: {label} did not remeasure: {}",
                cache[field]
            ));
        }
    }
    if cache["differences"] != 0 {
        failures.push(format!(
            "{app}: changed environment or sliced text differs from UIKit: {cache}"
        ));
    }
    if cache["fragmentCalls"] != 4 || !matches!(cache["fragmentBytes"].as_u64(), Some(1..=2048)) {
        failures.push(format!(
            "{app}: paragraph fragments did not share four keys: {cache}"
        ));
    }
    let bytes = &cache["environmentBytes"];
    if cache["environmentCalls"] != serde_json::json!([0, 1])
        || cache["environmentEntries"] != serde_json::json!([2, 2, 1])
        || !matches!(bytes[0].as_u64(), Some(1..))
        || bytes[0] != bytes[1]
        || !matches!(bytes[2].as_u64(), Some(after) if after > 0 && after < bytes[0].as_u64().unwrap_or(0))
    {
        failures.push(format!(
            "{app}: appearance or content size invalidated incorrectly: {cache}"
        ));
    }
    if !matches!(cache["bytesBeforeWarning"].as_u64(), Some(1..))
        || cache["bytesAfterWarning"] != 0
        || cache["callsAfterWarning"] != 1
    {
        failures.push(format!(
            "{app}: memory warning did not drop the metric cache: {cache}"
        ));
    }
    let full = &row["capacity"];
    if full["entryLimitedTable"][0] != 4096 {
        failures.push(format!("{app}: cache entries did not stop at 4096: {full}"));
    }
    if !matches!(
        full["byteLimitedTable"][1].as_u64(),
        Some(1_040_000..=1_048_576)
    ) || !matches!(full["entryLimitedTable"][1].as_u64(), Some(1..=1_048_576))
    {
        failures.push(format!(
            "{app}: metric table allocation did not stay within 1 MiB: {full}"
        ));
    }
    if full["styles"]
        != serde_json::json!([
            [64, full["expectedStyles"][0]],
            [16, full["expectedStyles"][1]]
        ])
    {
        failures.push(format!(
            "{app}: style cache entries exceeded their bounds: {full}"
        ));
    }
}

fn count_failures(row: &Value) -> Vec<String> {
    let mut failures = Vec::new();
    for (operation, allowed) in [("enter", 6), ("reenter", 0), ("edit", 1)] {
        let calls = row["moves"]
            .as_array()
            .and_then(|moves| moves.iter().find(|m| m["operation"] == operation))
            .and_then(|m| m["calls"].as_u64());
        let accepted = match operation {
            "enter" => matches!(calls, Some(1..=6)),
            _ => calls == Some(allowed),
        };
        if !accepted {
            failures.push(format!(
                "{operation}: {calls:?} UIKit calls, expected {allowed}"
            ));
        }
    }
    failures
}

fn read(device: &mut Simulator, product: &Product, mode: &str) -> Result<Value> {
    device.install(product)?;
    let path = device.documents(product)?.join(REPORT);
    if path.exists() {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    let mut args = vec!["--text-measurement", mode];
    if mode == "--text-measurement-two" {
        args.push("--two");
    }
    if mode == "--text-measurement-right-to-left" {
        args.extend([
            "-AppleTextDirection",
            "YES",
            "-NSForceRightToLeftWritingDirection",
            "YES",
        ]);
    }
    let pid = device.start(product, &args)?;
    let reading = device.tree(product, REPORT, pid);
    device.stop(pid)?;
    reading
}

fn cards(scratch: &Path, rows: usize) -> Result<PathBuf> {
    let path = scratch.join(format!("cards-{rows}"));
    fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    let fixture = root().join("apps/apple-list");
    fs::copy(fixture.join("app.json"), path.join("app.json")).map_err(|e| e.to_string())?;
    if !path.join("data").exists() {
        symlink(fixture.join("data"), path.join("data")).map_err(|e| e.to_string())?;
    }
    let images = path.join("assets");
    fs::create_dir_all(&images).map_err(|e| e.to_string())?;
    for (name, png) in [
        (
            "card.png",
            include_bytes!("measurement/card.png").as_slice(),
        ),
        (
            "alternate.png",
            include_bytes!("measurement/alternate.png").as_slice(),
        ),
    ] {
        fs::write(images.join(name), png).map_err(|e| e.to_string())?;
    }
    let authored = include_str!("measurement/cards.contract");
    assert_eq!(authored.matches("ROW_COUNT").count(), 1);
    let source = path.join("app.contract");
    fs::write(&source, authored.replace("ROW_COUNT", &rows.to_string()))
        .map_err(|e| e.to_string())?;
    Ok(source)
}
