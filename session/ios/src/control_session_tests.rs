//! Drives the shared control sequences through real UIKit input on a pooled simulator.
use crate::pool::Device;
use exact_apple_tool::{build, root, run, strings};
use exact_session_host::lease::Holder;
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

fn xcode_command(
    developer: &str,
    project: &Path,
    derived: &Path,
    destination: &str,
    action: &str,
) -> Result<Command, String> {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let tools = Path::new(developer).join("usr/bin");
    // Xcode's diagnostic subprocess can look up simctl with DEVELOPER_DIR unset.
    let path =
        std::env::join_paths(std::iter::once(tools).chain(std::env::split_paths(&inherited)))
            .map_err(|error| format!("cannot add the selected developer tools to PATH: {error}"))?;
    let mut command = Command::new("xcodebuild");
    command.env("DEVELOPER_DIR", developer);
    command.env("PATH", path);
    command.current_dir(root()).args([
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
        "-destination",
        destination,
        action,
    ]);
    Ok(command)
}

fn xcode(mut command: Command) -> Result<String, String> {
    let output = command.output().map_err(|error| {
        format!("cannot start {command:?}: {error}; check the Xcode installation")
    })?;
    if !output.status.success() {
        return Err(format!(
            "{command:?} refused ({}):\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

#[test]
fn xcodebuild_inherits_resolved_developer_directory() {
    let developer = "/Test Xcode.app/Contents/Developer";
    let command = xcode_command(
        developer,
        Path::new("Observe.xcodeproj"),
        Path::new("Derived"),
        "generic/platform=iOS Simulator",
        "build-for-testing",
    )
    .unwrap();
    assert!(
        command.get_envs().any(|(key, value)| {
            key == "DEVELOPER_DIR" && value == Some(std::ffi::OsStr::new(developer))
        }),
        "xcodebuild must receive the resolved DEVELOPER_DIR"
    );
    let tools = command
        .get_envs()
        .find(|(key, _)| *key == "PATH")
        .and_then(|(_, value)| value)
        .and_then(|path| std::env::split_paths(path).next());
    assert_eq!(tools, Some(Path::new(developer).join("usr/bin")));
}

fn observe() -> Result<(Value, Vec<Value>), Box<dyn std::error::Error>> {
    let root = root();
    let fixture = root.join("apple/tool/tests/control_session");
    let base = std::env::var_os("EXACT_HOURLY_PRODUCTS")
        .map(Into::into)
        .unwrap_or_else(|| root.join("target"));
    let scratch = base.join("native-control-observer");
    let source = scratch.join("fixture");
    fs::create_dir_all(&source)?;
    fs::copy(root.join("apps/hello/app.json"), source.join("app.json"))?;
    run(
        "bun",
        &strings(&[
            fixture.join("fixtures.mjs").to_str().unwrap(),
            source.to_str().unwrap(),
        ]),
    )
    .map_err(|e| e.to_string())?;
    let project = scratch.join("Observe.xcodeproj");
    let scheme = "xcshareddata/xcschemes/Observe.xcscheme";
    fs::create_dir_all(project.join(scheme).parent().unwrap())?;
    let template = root.join("apple/tool/tests/dialog_access/Observe.xcodeproj");
    for file in ["project.pbxproj", scheme] {
        fs::copy(template.join(file), project.join(file))?;
    }
    let mut swift = fs::read(fixture.join("Observe.swift"))?;
    swift.extend(fs::read(source.join("cases.swift"))?);
    fs::write(scratch.join("Observe.swift"), swift)?;
    let derived = scratch.join("Derived");
    let developer = match std::env::var("DEVELOPER_DIR") {
        Ok(path) if !path.is_empty() => path,
        _ => {
            let xcodebuild = run("xcrun", &strings(&["--find", "xcodebuild"]))
                .map_err(|error| error.to_string())?;
            Path::new(&xcodebuild)
                .ancestors()
                .nth(3)
                .and_then(Path::to_str)
                .ok_or("xcrun returned no developer directory; set DEVELOPER_DIR")?
                .into()
        }
    };
    xcode(xcode_command(
        &developer,
        &project,
        &derived,
        "generic/platform=iOS Simulator",
        "build-for-testing",
    )?)?;

    build::prebuild(true).map_err(|e| e.to_string())?;
    let [release, development] = [false, true].map(|development| {
        build::build_app_from(
            build::Options {
                reference: false,
                simulator: true,
                development,
            },
            "native-controls",
            &source.join("app.contract"),
        )
    });
    let (release, development) = (
        release.map_err(|e| e.to_string())?,
        development.map_err(|e| e.to_string())?,
    );
    let holder = Holder::current("native-controls", &source)?;
    let mut device = Device::lease(holder, &release.identifier, true, |_| Ok(()))?;
    let report = (|| {
        device.install(&release)?;
        device.install(&development)?;
        xcode(xcode_command(
            &developer,
            &project,
            &derived,
            &format!("id={}", device.id),
            "test-without-building",
        )?)
    })();
    let returned = device.delete();
    let report = report?;
    returned?;
    let observations = report
        .lines()
        .filter_map(|line| line.strip_prefix("CONTROL-CENSUS "))
        .map(serde_json::from_str)
        .collect::<Result<Vec<_>, _>>()?;
    let census = serde_json::from_slice(&fs::read(source.join("census.json"))?)?;
    Ok((census, observations))
}

#[test]
#[ignore = "drives both native publications with XCTest on a pooled simulator"]
fn native_control_sequences() {
    let (census, mut observed) = observe().unwrap_or_else(|error| panic!("{error}"));
    let seeds = observed
        .extract_if(.., |row| {
            row["flavor"] != "release" && row["flavor"] != "development"
        })
        .collect::<Vec<_>>();
    if let Some(path) = std::env::var_os("EXACT_NATIVE_CONTROL_CENSUS") {
        let report = json!({ "classification": census, "observations": observed, "seeds": seeds });
        fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    let [seed, composition] = seeds.as_slice() else {
        panic!("the two seeds produced {} observations", seeds.len());
    };
    assert_eq!(seed["flavor"], "field-keeps-rejected");
    let seed_steps = seed["steps"].as_array().unwrap();
    let (edit, preceding) = seed_steps.split_last().unwrap();
    assert!(
        preceding.iter().all(|step| step["agrees"] == true),
        "{seed}"
    );
    assert!(
        edit["kind"] == "type"
            && edit["host"] != edit["expectedHost"]
            && edit["app"] == edit["expectedApp"],
        "the seed must leave a rejected edit in the editor: {seed}"
    );
    eprintln!("rejected edit seed refused at type: {}", edit["host"]);

    assert_eq!(composition["flavor"], "field-repeats-composition-end");
    assert_eq!(composition["id"], "ime-cancel-heard");
    let steps = composition["steps"].as_array().unwrap();
    let (end, preceding) = steps.split_last().unwrap();
    assert!(
        preceding.iter().all(|step| step["agrees"] == true),
        "{composition}"
    );
    assert!(
        end["kind"] == "abandon"
            && end["agrees"] == false
            && end["host"] == end["expectedHost"]
            && end["expectedApp"] == "Read | t=A | n=0 | t_input_n=2 | t_input_v=A"
            && end["app"] == "Read | t=A | n=0 | t_input_n=3 | t_input_v=A",
        "the composition seed must repeat the cancellation: {composition}"
    );
    eprintln!("composition seed refused at cancellation: {}", end["app"]);

    let driven = census
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["status"] == "driven");
    let mut failures = Vec::new();
    let mut expected = 0;
    let mut matched = 0;
    let mut checkpoints = 0;
    for row in driven {
        let id = row["id"].as_str().unwrap();
        let awaited = match id {
            "own-unbound-text" => Some("the scene must distinguish a field with no bound value"),
            "end-unread-editable" | "end-unread-editable-turn" => {
                Some("the scene must carry authored editability and reader presence")
            }
            "own-change-equal"
            | "own-change-refused"
            | "turn-wins"
            | "turn-unrelated-draft"
            | "turn-unrelated-work"
            | "turn-equal-draft"
            | "turn-shared-equal"
            | "turn-derived-equal"
            | "turn-derived-draft"
            | "turn-disables"
            | "turn-refused"
            | "ime-cancel-keeps-draft"
            | "door-removed-draft"
            | "door-removed-change" => {
                Some("UIKit needs the field's change reader and a typed change delivery")
            }
            _ => None,
        };
        for flavor in ["release", "development"] {
            expected += 1;
            let hits: Vec<_> = observed
                .iter()
                .filter(|w| w["id"] == id && w["flavor"] == flavor)
                .collect();
            let [hit] = hits.as_slice() else {
                panic!(
                    "{flavor} {id} produced {} observations, expected 1",
                    hits.len()
                );
            };
            let steps = hit["steps"].as_array().unwrap();
            assert!(!steps.is_empty(), "{hit}");
            checkpoints += steps.len();
            let mismatches: Vec<_> = steps
                .iter()
                .enumerate()
                .filter(|(_, step)| step["agrees"] != true)
                .collect();
            match (awaited, mismatches.as_slice()) {
                (Some(reason), [(_, first), ..])
                    if first["kind"] == "type" && first["app"] == first["expectedApp"] =>
                {
                    eprintln!("{flavor} {id} awaits {reason}");
                }
                (Some(reason), [(_, first)])
                    if matches!(first["kind"].as_str(), Some("commit" | "abandon" | "blur"))
                        && first["host"] == first["expectedHost"]
                        && first["app"] != first["expectedApp"] =>
                {
                    eprintln!("{flavor} {id} awaits {reason}");
                }
                (Some(reason), []) => failures.push(format!(
                    "{flavor} {id} agrees; remove its awaited entry ({reason})"
                )),
                (_, []) => matched += 1,
                (_, differences) => {
                    for (index, step) in differences {
                        failures.push(format!("{flavor} {id} at {index}: {step}"));
                    }
                }
            }
        }
    }
    assert!(
        expected >= 68,
        "accepted {expected} sequence and publication pairs"
    );
    assert_eq!(observed.len(), expected, "unexpected sequence observations");
    eprintln!(
        "{matched}/{expected} sequence and publication pairs agree across {checkpoints} checkpoints; {} unexpected mismatches",
        failures.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "measures settlement work on pooled UIKit publications"]
fn unrelated_turns_skip_pending_fields() {
    use std::time::{Duration, Instant};

    let repo = root();
    let base = std::env::var_os("EXACT_HOURLY_PRODUCTS")
        .map(Into::into)
        .unwrap_or_else(|| repo.join("target"));
    let source = base.join("native-control-work");
    fs::create_dir_all(&source).unwrap();
    fs::copy(repo.join("apps/hello/app.json"), source.join("app.json")).unwrap();
    build::prebuild(true).unwrap();
    let steps = [
        json!({"compose-undelivered":"marked", "press":"Replace"}),
        json!({"press":"Other"}),
        json!({"unmark":"yes"}),
        json!({"edits":"a", "buffer-before-ack":"ab"}),
        json!({"press":"Other"}),
        json!({"edits":"ab"}),
    ];
    let mut failures = Vec::new();
    for tabs in [false, true] {
        for count in [8, 64] {
            let mut text = "routes nav\n  tab home \"/\"\n".to_owned();
            if tabs {
                text.push_str("  tab away \"/away\"\n");
            }
            text.push_str(include_str!(
                "../../../apple/tool/tests/navigation/field_turn.contract"
            ));
            for index in 1..count {
                text.push_str(&format!(
                    "              input value=\"Other\" aria-label=\"Field {index}\"\n"
                ));
            }
            let path = source.join("app.contract");
            fs::write(&path, text).unwrap();
            for development in [false, true] {
                let product = build::build_app_from(
                    build::Options {
                        simulator: true,
                        development,
                        reference: false,
                    },
                    "native-control-work",
                    &path,
                )
                .unwrap();
                fs::write(
                    product.bundle.join("walk.json"),
                    serde_json::to_vec(&steps).unwrap(),
                )
                .unwrap();
                run(
                    "/usr/bin/codesign",
                    &strings(&["--force", "--sign", "-", product.bundle.to_str().unwrap()]),
                )
                .unwrap();
                let holder = Holder::current("native-control-work", &source).unwrap();
                let mut device =
                    Device::lease(holder, &product.identifier, false, |_| Ok(())).unwrap();
                device.install(&product).unwrap();
                let documents = device.documents(&product).unwrap();
                let seeds: &[&str] = match (development, tabs, count) {
                    (true, false, 8) => &["", "field-extra-work", "field-drops-postponed"],
                    (true, _, _) => &["", "field-extra-work"],
                    _ => &[""],
                };
                for &seed in seeds {
                    let name = format!("work-{count}-{tabs}-{development}-{seed}.json");
                    let pid = device
                        .start(
                            &product,
                            &[
                                "--tree",
                                &name,
                                "--navigation-walk",
                                "walk.json",
                                "--applier-seed",
                                seed,
                            ],
                        )
                        .unwrap();
                    let mut last = Value::Null;
                    for index in 0..=steps.len() {
                        let checkpoint = if index == steps.len() {
                            name.clone()
                        } else {
                            format!("{name}.{index}")
                        };
                        let started = Instant::now();
                        let bytes = loop {
                            match fs::read(documents.join(&checkpoint)) {
                                Ok(bytes) => break bytes,
                                Err(e)
                                    if e.kind() == std::io::ErrorKind::NotFound
                                        && started.elapsed() < Duration::from_secs(30) =>
                                {
                                    std::thread::sleep(Duration::from_millis(20));
                                }
                                Err(e) => {
                                    panic!("UIKit did not write checkpoint {checkpoint}: {e}")
                                }
                            }
                        };
                        last = serde_json::from_slice(&bytes).unwrap();
                        assert_eq!(last["walk"].as_array().unwrap().len(), index + 1, "{last}");
                        if index != steps.len() {
                            fs::write(documents.join(format!("{checkpoint}.advance")), b"")
                                .unwrap();
                        }
                    }
                    device.stop(pid).unwrap();
                    let walk = last["walk"].as_array().unwrap();
                    let shown = |index: usize, label: &str| {
                        walk[index]["labels"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|row| row["shown"] == true && row["text"] == label)
                    };
                    let prefix = format!(
                        "{count} fields tabs={tabs} development={development} seed={seed:?}"
                    );
                    if seed == "field-drops-postponed" {
                        assert_eq!(walk[2]["edit"]["marked"], true, "{walk:?}");
                        assert_eq!(walk[3]["edit"]["marked"], false, "{walk:?}");
                        assert_eq!(walk[3]["edit"]["text"], walk[2]["edit"]["text"]);
                        assert_ne!(walk[3]["edit"]["text"], "App");
                        assert!(shown(3, "Model: App"));
                        eprintln!("{prefix}: deferred write seed refused at composition end");
                        continue;
                    }
                    let setup = walk[1]["edit"]["marked"] == true
                        && walk[2]["edit"]["marked"] == true
                        && walk[2]["edit"]["text"] == walk[1]["edit"]["text"]
                        && shown(2, "Model: App")
                        && shown(2, "Tick: 1")
                        && walk[3]["edit"]["text"] == "App"
                        && walk[3]["edit"]["marked"] == false
                        && walk[3]["ackBeforeBuffer"] == true
                        && walk[4]["edit"]["text"] == "ab"
                        && shown(4, "Model: a")
                        && walk[5]["edit"]["text"] == "ab"
                        && shown(5, "Model: a")
                        && shown(5, "Tick: 2")
                        && walk[6]["edit"]["text"] == "ab"
                        && shown(6, "Model: ab");
                    if !setup {
                        let values: Vec<_> = walk.iter().map(|row| &row["edit"]).collect();
                        failures.push(format!(
                            "{prefix}: the deferred write or newer edit disagrees: {values:?}"
                        ));
                    }
                    if development && seed.is_empty() {
                        let writes = &walk[3]["work"]["field-write"];
                        eprintln!(
                            "{prefix} composition end: {writes} writes; {} ms",
                            walk[3]["milliseconds"]
                        );
                        if writes != 1 {
                            failures
                                .push(format!("{prefix}: the deferred write ran {writes} times"));
                        }
                    }
                    for index in [2, 5] {
                        if !development {
                            continue;
                        }
                        let work = &walk[index]["work"];
                        let read_count = |key: &str| work[key].as_u64().unwrap_or(0);
                        let counts = [
                            "field-read",
                            "field-edit-read",
                            "field-write",
                            "field-settle",
                        ]
                        .map(read_count);
                        let turns = read_count("input-turn");
                        let attempts = read_count("publication-attempt");
                        eprintln!("{prefix} checkpoint {index}: reads, input reads, writes, settlements {counts:?}; turns {turns}; attempts {attempts}; {} ms", walk[index]["milliseconds"]);
                        if turns != 1
                            || !(1..=4).contains(&attempts)
                            || (seed.is_empty() && counts != [0; 4])
                            || (!seed.is_empty() && counts[0] < count as u64)
                        {
                            failures.push(format!("{prefix} checkpoint {index}: refuses work {counts:?}, {turns} turns, {attempts} publication attempts"));
                        }
                    }
                }
                device.delete().unwrap();
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
