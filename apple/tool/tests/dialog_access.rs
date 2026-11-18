//! A separate XCTest process reads each native publication and taps its controls.
use exact_apple_tool::{
    build::{self, Options},
    root, run,
    simulator::Simulator,
    strings, Result,
};

#[test]
#[ignore = "requires the simulator prebuild and reads UIKit accessibility from a separate process"]
fn dialog_accessibility_follows_uikit_presentation() -> Result<()> {
    let fixture = root().join("apple/tool/tests/dialog_access");
    let mut products = vec![];
    for (name, file) in [
        ("dialog-access", "app.contract"),
        ("sheet-access", "sheet.contract"),
        ("nested-sheet-access", "nested.contract"),
    ] {
        for development in [true, false] {
            products.push((
                name,
                development,
                build::build_app_from(
                    Options {
                        simulator: true,
                        development,
                        reference: false,
                    },
                    name,
                    &fixture.join(file),
                )?,
            ));
        }
    }
    let project = fixture.join("Observe.xcodeproj");
    let derived = root().join("target/dialog-xctest");
    let common = strings(&[
        "-project",
        project.to_str().unwrap(),
        "-scheme",
        "Observe",
        "-derivedDataPath",
        derived.to_str().unwrap(),
        "-jobs",
        "8",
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

    let device = Simulator::named(&format!("dialog-access-{}", std::process::id()))?;
    for (_, _, product) in &products {
        device.install(product)?;
    }
    let destination = format!("id={}", device.id);
    let mut command = common;
    command.extend(strings(&[
        "-destination",
        &destination,
        "test-without-building",
    ]));
    let mut failures = vec![];
    match run("xcodebuild", &command) {
        Ok(report) => {
            for line in report
                .lines()
                .filter(|line| line.contains("Test Case") || line.contains("Executed "))
            {
                eprintln!("{line}");
            }
        }
        Err(error) => failures.push(error.to_string()),
    }
    for (name, development, product) in products {
        let documents = device.documents(&product)?;
        let read = |witness: &str| -> Vec<Vec<String>> {
            let path = documents.join(format!("dialog-access-{witness}.json"));
            match std::fs::read(&path) {
                Ok(bytes) => serde_json::from_slice(&bytes).unwrap(),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => vec![],
                Err(error) => panic!("dialog accessibility witness {witness}: {error}"),
            }
        };
        let expect = |actual: &[Vec<String>], phase: &str, label: &str| {
            actual.iter().any(|row| {
                row.first().is_some_and(|first| first == phase)
                    && row.iter().any(|word| word == label)
            })
        };
        let (trace, wanted) = match name {
            "dialog-access" => ("unrelated", vec![("unrelated", "Visible sibling")]),
            "sheet-access" => (
                "sheet",
                vec![("show", "Sheet details"), ("close", "Open details")],
            ),
            _ => (
                "nested",
                vec![
                    ("detached", "Visible sibling"),
                    ("show", "Outer sheet"),
                    ("show", "Inner sheet"),
                    ("close", "Open inner"),
                ],
            ),
        };
        let witness = read(trace);
        for (phase, label) in wanted {
            let matched = witness
                .iter()
                .filter(|row| expect(std::slice::from_ref(row), phase, label))
                .count();
            if matched != 1 {
                failures.push(format!(
                    "{name} development={development}: {matched} occurrences of {phase} {label:?} in {witness:?}"
                ));
            }
        }
        if name == "nested-sheet-access" {
            if !witness
                .iter()
                .any(|row| row.first().is_some_and(|kind| kind == "inner-cover"))
                || expect(&witness, "inner-cover", "Outer content")
            {
                failures.push(format!(
                    "the nested sheet left its presenter reachable: {witness:?}"
                ));
            }
            if development {
                let seeded = read("nested-seed");
                if !expect(&seeded, "inner-cover", "Outer content")
                    || !seeded
                        .iter()
                        .any(|row| row.first().is_some_and(|kind| kind == "detached"))
                    || expect(&seeded, "detached", "Visible sibling")
                {
                    failures.push(format!("the unscoped seed did not expose the parent and hide the background: {seeded:?}"));
                } else {
                    eprintln!("unscoped seed refused: inner sheet exposes its presenter and a detached sheet hides the background");
                }
            }
        }
        if name == "dialog-access" && development {
            let seeded = read("unrelated-seed");
            if !seeded
                .iter()
                .any(|row| row.first().is_some_and(|kind| kind == "unrelated"))
                || expect(&seeded, "unrelated", "Visible sibling")
            {
                failures.push(format!(
                    "the unscoped seed did not hide the unrelated background: {seeded:?}"
                ));
            } else {
                eprintln!("unscoped seed refused: a plain UIKit presentation hides the background");
            }
        }
        if name == "sheet-access" && development {
            let seeded = read("no-focus");
            if !seeded
                .iter()
                .any(|row| row.first().is_some_and(|kind| kind == "launch"))
                || seeded.iter().any(|row| {
                    row.first()
                        .is_some_and(|kind| matches!(kind.as_str(), "show" | "close"))
                })
            {
                failures.push(format!(
                    "the no-focus seed did not run without announcements: {seeded:?}"
                ));
            } else {
                eprintln!("sheet focus seed refused: no show or close announcement");
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}
