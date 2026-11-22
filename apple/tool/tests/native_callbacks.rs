use exact_apple_tool::{
    build::{self, Options, Product},
    root, run,
    simulator::Simulator,
    strings, Result,
};
use serde_json::{json, Value};
use std::{fs, path::PathBuf};

fn fixture(rows: usize, images: bool) -> Result<PathBuf> {
    let dir = root().join(format!("target/native-callbacks/{rows}-{images}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::copy(root().join("apps/hello/app.json"), dir.join("app.json"))
        .map_err(|e| e.to_string())?;
    let mut source = include_str!("navigation/native_callbacks.contract").to_owned();
    if images {
        source += "      image \"symbol:star\" width=16 height=16\n";
    }
    source += &format!("      for i in range({rows}) key=i\n        text `retained ${{i}}`\n");
    let path = dir.join("app.contract");
    fs::write(&path, source).map_err(|e| e.to_string())?;
    let plan = contract::compile_path(&path).map_err(|e| format!("{e:?}"))?;
    assert_eq!(exact_apple_tool::selection::native(&plan, "Image"), images);
    Ok(path)
}

fn read(device: &mut Simulator, product: &Product, case: &str, seed: &str) -> Result<Value> {
    let steps = match case {
        "request-drop" => vec![
            json!({"show-dialog": "Retry sheet"}),
            json!({"native-capture": "retry"}),
            json!({"native-request-ui": "drop"}),
            json!({"native-request-setup": "publish"}),
            json!({"show-dialog": "Retry sheet"}),
            json!({"native-request-ui": "retry-drop"}),
        ],
        "request-abort" => vec![
            json!({"show-dialog": "Retry sheet"}),
            json!({"native-capture": "retry"}),
            json!({"native-request-setup": "Arm request abort"}),
            json!({"native-request-ui": "abort"}),
            json!({"native-request-setup": "Permit request"}),
            json!({"native-request-ui": "retry-abort"}),
        ],
        "abort" => vec![json!({"native-abort": "yes"})],
        _ => vec![
            json!({"native-capture": case}),
            json!({"press": "Publish step"}),
            json!({"native-callback": case}),
        ],
    };
    fs::write(
        product.bundle.join("walk.json"),
        serde_json::to_vec(&steps).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    run(
        "/usr/bin/codesign",
        &strings(&["--force", "--sign", "-", product.bundle.to_str().unwrap()]),
    )?;
    device.install(product)?;
    let capture = std::time::SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap()
        .as_nanos();
    let filename = format!("native-{case}-{seed}-{capture}.json");
    let args = [
        "--tree",
        &filename,
        "--navigation-walk",
        "walk.json",
        "--url",
        if case == "back" { "/detail" } else { "/" },
        "--applier-seed",
        seed,
    ];
    let pid = device.start(product, &args)?;
    let result = (|| -> Result<Value> {
        let documents = device.documents(product)?;
        for index in 0..steps.len() {
            let checkpoint = format!("{filename}.{index}");
            let observed = device.tree_in(&documents, &checkpoint, pid)?;
            let refusal = observed["walk"][index]["refusal"]
                .as_str()
                .unwrap_or("missing refusal field");
            let expected_abort = index > 0 && steps[index - 1]["native-request-ui"] == "abort";
            if (expected_abort && !refusal.contains("CommitRefused"))
                || (!expected_abort && !refusal.is_empty())
            {
                return Err(format!("{case} checkpoint {index}: {refusal}").into());
            }
            fs::write(documents.join(format!("{checkpoint}.advance")), [])
                .map_err(|e| e.to_string())?;
        }
        let result = device.tree_in(&documents, &filename, pid)?;
        let end = &result["walk"][steps.len()]["refusal"];
        if end != "" {
            return Err(format!("{case} final checkpoint: {end}").into());
        }
        Ok(result)
    })();
    let stopped = device.stop(pid);
    let result = result?;
    stopped?;
    Ok(result)
}

fn request_retry_findings(case: &str, record: &Value) -> Vec<String> {
    let (first, retry, first_turns) = if case == "request-drop" {
        (2, 5, 0)
    } else {
        (3, 5, 1)
    };
    let mut failures = Vec::new();
    for (index, turns, publications, presented) in
        [(first, first_turns, 0, true), (retry, 2, 2, false)]
    {
        let sample = &record["walk"][index]["nativeRequest"];
        eprintln!("{case} attempt {index}: {sample}");
        if sample["pending"] != false {
            failures.push(format!(
                "{case} attempt {index} kept its pending request: {sample}"
            ));
        }
        if sample["queued"] != true
            || sample["turns"] != turns
            || sample["publications"] != publications
            || sample["presentedBefore"] != true
            || sample["presented"] != presented
            || sample["priorDecision"] != 73
        {
            failures.push(format!(
                "{case} attempt {index} settled incorrectly: {sample}"
            ));
        }
    }
    let labels = &record["walk"][retry + 1]["labels"];
    if !labels.as_array().is_some_and(|labels| {
        labels
            .iter()
            .any(|label| label["text"] == "Callbacks: 2, publications: 0")
    }) {
        failures.push(format!(
            "{case}: accepted Cancel and Close must each run once: {labels}"
        ));
    }
    failures
}

fn findings(case: &str, record: &Value) -> Vec<String> {
    let step = &record["walk"][2];
    let Some(samples) = step["nativeCallbacks"].as_array() else {
        return vec![format!("missing native witness: {record}")];
    };
    if samples.len() != 4 {
        return vec![format!("expected four comparisons: {samples:?}")];
    }
    let mut failures = Vec::new();
    for (i, comparison) in ["identity", "revision", "generation", "previous"]
        .into_iter()
        .enumerate()
    {
        let sample = &samples[i];
        let admitted = comparison == "previous";
        let wanted_turns = u64::from(admitted);
        let wanted_url = match (case, admitted) {
            ("back", false) => "/detail",
            ("tab", true) => "/second",
            _ => "/",
        };
        let state = if admitted {
            sample["decision"] == 43
                && sample["error"] == ""
                && sample["allowed"] == 0
                && record["walk"][3]["labels"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|label| label["text"] == "Callbacks: 1, publications: 1")
        } else {
            sample["prior"] == sample["decision"]
                && sample["priorAllowed"] == sample["allowed"]
                && sample["error"] == "unknown native event; regenerate the scene table"
        };
        eprintln!(
            "{case} {comparison}: {} turns, {} publications in {} ms",
            sample["turns"], sample["publications"], sample["milliseconds"]
        );
        if sample["comparison"] != comparison
            || sample["accepted"] != true
            || sample["runAccepted"] != true
            || sample["ran"] != admitted
            || sample["turns"] != wanted_turns
            || sample["publications"] != wanted_turns
            || sample["url"] != wanted_url
            || sample["refusal"] != ""
            || !state
        {
            failures.push(format!("{case} {comparison} comparison: {sample}"));
        }
    }
    failures
}

#[test]
#[ignore = "runs captured native callbacks through development and release UIKit products"]
fn native_callbacks_match_their_publication() -> Result<()> {
    build::prebuild(true)?;
    let mut device = Simulator::named(&format!("native-callbacks-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        let mut failures = Vec::new();
        for rows in [8, 64] {
            for images in [false, true] {
                let source = fixture(rows, images)?;
                for development in [true, false] {
                    eprintln!("{rows} retained, images={images}, development={development}");
                    let product = build::build_app_from(
                        Options {
                            simulator: true,
                            development,
                            reference: false,
                        },
                        "native-callbacks",
                        &source,
                    )?;
                    for case in ["tab", "back", "activate", "close", "request"] {
                        failures.extend(findings(
                            case,
                            &read(&mut device, &product, case, "control")?,
                        ));
                    }
                    for case in ["request-drop", "request-abort"] {
                        let request = read(&mut device, &product, case, "control")?;
                        failures.extend(request_retry_findings(case, &request));
                        if development && rows == 8 {
                            let seed = "dialog-keeps-stale-request";
                            let request = read(&mut device, &product, case, seed)?;
                            let observed = request_retry_findings(case, &request);
                            if let Some(why) = observed
                                .iter()
                                .find(|why| why.contains("kept its pending request"))
                            {
                                eprintln!("{seed} refused: {why}");
                            } else {
                                failures.push(format!("{seed} escaped {case}: {observed:?}"));
                            }
                        }
                    }
                    let abort = read(&mut device, &product, "abort", "control")?;
                    let sample = &abort["walk"][0]["nativeAbort"];
                    let state = &abort["walk"][1];
                    eprintln!("native abort: {sample}");
                    if sample["runAccepted"] != false
                        || sample["turns"] != 1
                        || sample["publications"] != 0
                        || sample["prior"] != sample["decision"]
                        || !sample["error"]
                            .as_str()
                            .is_some_and(|error| error.contains("CommitRefused"))
                        || !state["labels"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|label| label["text"] == "Callbacks: 0, publications: 0")
                    {
                        failures.push(format!("native abort: {sample}; {state}"));
                    }
                    if development && rows == 8 {
                        for comparison in ["identity", "revision", "generation", "previous"] {
                            let seed = format!("native-ignores-{comparison}");
                            let record = read(&mut device, &product, "activate", &seed)?;
                            let rows = findings("activate", &record);
                            let reason = format!("activate {comparison} comparison:");
                            if let Some(refusal) = rows.iter().find(|row| row.starts_with(&reason))
                            {
                                eprintln!("{seed} refused: {refusal}");
                            } else {
                                failures.push(format!("{seed} escaped: {record}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}
