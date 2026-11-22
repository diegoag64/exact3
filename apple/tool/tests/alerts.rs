//! Native alert and sheet presentation, authored actions, and the resident session's input.
#[path = "../../../tools/browser/cargo.rs"]
mod tools;
use exact_apple_tool::{
    build::{self, Options},
    root,
    simulator::Simulator,
    Result,
};
use std::fs;
#[test]
fn alert_fixture_selects_native_presentation() {
    let plan = contract::compile_path(&root().join("apps/apple-alerts/app.contract")).unwrap();
    assert!(exact_apple_tool::selection::alerts(&plan));
}
#[test]
#[ignore = "presents native alerts and sheets on a dedicated simulator"]
fn alerts_equal_independent_controllers_and_actions_return_through_the_door() -> Result<()> {
    build::prebuild(true)?;
    run(true)?;
    run(false)
}
fn run(development: bool) -> Result<()> {
    let product = build::build_app(
        Options {
            simulator: true,
            development,
            reference: false,
        },
        "apple-alerts",
    )?;
    let mut device = Simulator::named(&format!("afield1-alerts-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        device.install(&product)?;
        let development_seeds = [
            "control",
            "alert-title",
            "alert-message",
            "alert-action-style",
            "alert-loses-action",
            "alert-keeps-open",
            "sheet-not-sheet",
            "alert-handler-before-dismiss",
            "stale-generation-accepted",
            "cancel-request-ignored",
            "alert-keeps-action-update",
            "disabled-update",
            "disabled-update-accepted",
            "retired-alert-handler",
        ];
        let seeds = if development {
            &development_seeds[..]
        } else {
            &["control", "retired-alert-handler"][..]
        };
        for &seed in seeds {
            let report = device.documents(&product)?.join("alerts.json");
            let _ = fs::remove_file(&report);
            let disabled = seed.starts_with("disabled-update");
            let applier_seed = if seed == "disabled-update" {
                "control"
            } else if seed == "disabled-update-accepted" {
                "alert-keeps-action-update"
            } else {
                seed
            };
            let mut args = vec!["--alerts-suite", "--applier-seed", applier_seed];
            if disabled {
                args.push("--alerts-disabled-update");
            }
            if seed == "retired-alert-handler" {
                args.push("--retired-alert-handler");
            }
            let pid = device.start(&product, &args)?;
            let row = device.tree(&product, "alerts.json", pid);
            device.stop(pid)?;
            let row = row?;
            let failures = row["failures"].as_array().ok_or("missing failures")?;
            if seed == "control" || seed == "disabled-update" {
                assert!(failures.is_empty(), "{row}");
            } else if seed == "retired-alert-handler" {
                assert!(
                    failures.iter().any(|failure| failure
                        == "stage 3 retired alert action dispatched to the replacement"),
                    "{seed} escaped: {row}"
                );
            } else {
                assert!(!failures.is_empty(), "{seed} escaped: {row}");
            }
            eprintln!(
                "{seed}: {} comparisons; {} refusals",
                row["comparisons"],
                failures.len()
            );
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}

#[test]
#[ignore = "drives alert actions and presentation waits through the real CLI on its own simulator"]
fn resident_alert_press_show_and_presented_wait() -> Result<()> {
    use serde_json::{json, Value};
    use std::{path::Path, process::Command};
    fn command(app: &Path, words: &[&str]) -> Value {
        let output = Command::new(tools::tool(
            &root(),
            "exact",
            &["-p", "exact-cli", "--bins"],
        ))
        .args(words)
        .arg("--json")
        .current_dir(app)
        .output()
        .unwrap();
        let value: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|_| panic!("{words:?}: {}", String::from_utf8_lossy(&output.stderr)));
        eprintln!("{words:?}: {}", value["result"]);
        assert!(
            output.status.success() && value["verdict"] == "pass",
            "{words:?}: {value}"
        );
        value
    }
    struct Closing(std::path::PathBuf);
    impl Drop for Closing {
        fn drop(&mut self) {
            for words in [["close", "ios"].as_slice(), ["close"].as_slice()] {
                let _ = Command::new(tools::tool(
                    &root(),
                    "exact",
                    &["-p", "exact-cli", "--bins"],
                ))
                .args(words)
                .arg("--json")
                .current_dir(&self.0)
                .output();
            }
        }
    }
    fn lease(path: &Path) -> Option<Value> {
        for entry in fs::read_dir(path).ok()?.flatten() {
            let p = entry.path();
            if p.file_name()?.to_str()? == "lease.json" {
                return serde_json::from_slice(&fs::read(p).ok()?).ok();
            }
            if p.is_dir() {
                if let Some(v) = lease(&p) {
                    return Some(v);
                }
            }
        }
        None
    }
    let _ = tools::tool(&root(), "exact", &["-p", "exact-cli", "--bins"]);
    let app = root().join(format!("target/afield2-alert-cli-{}", std::process::id()));
    fs::create_dir_all(&app).map_err(|e| e.to_string())?;
    for file in ["app.contract", "app.json"] {
        fs::copy(root().join("apps/apple-alerts").join(file), app.join(file))
            .map_err(|e| e.to_string())?;
    }
    let closing = Closing(app.clone());
    command(&app, &["open", "/"]);
    command(&app, &["open", "ios", "/"]);
    let held = lease(&app.join(".exact")).expect("one owned simulator lease");
    fs::write(
        app.join("owned-device.json"),
        serde_json::to_vec(&held).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    let device = held["device"].as_str().unwrap().to_string();
    for (action, state) in [("remove", "remove|1"), ("cancel", "remove|2")] {
        command(&app, &["press", "ios", "open"]);
        command(&app, &["wait", "ios", "--presented", "--within", "3000"]);
        let shown = command(&app, &["show", "ios", "alert"]);
        assert_eq!(
            shown["result"]["texts"],
            json!([
                "Remove item?",
                "This cannot be undone.",
                "Cancel",
                "Keep",
                "Remove"
            ]),
            "{shown}"
        );
        let pressed = command(&app, &["press", "ios", action]);
        assert_eq!(pressed["result"]["through"], "platform", "{pressed}");
        command(&app, &["wait", "ios", "--presented", "--within", "3000"]);
        let shown = command(&app, &["show", "ios", "state"]);
        assert_eq!(shown["result"]["texts"], json!([state]), "{shown}");
        let hidden = command(&app, &["show", "ios"]);
        let texts = hidden["result"]["texts"]
            .as_array()
            .expect("platform screen texts");
        assert!(
            !texts.iter().any(|t| t == "Remove item?"
                || t == "This cannot be undone."
                || t == "Cancel"
                || t == "Remove"),
            "dismissed alert remains visible: {hidden}"
        );
    }
    command(&app, &["close", "ios"]);
    command(&app, &["close"]);
    drop(closing);
    let registry = exact_session_host::lease::Registry::machine().map_err(|e| e.to_string())?;
    assert!(
        !registry
            .list()
            .map_err(|e| e.to_string())?
            .iter()
            .any(|l| l.alive && l.holder.session == held["holder"].as_str().unwrap()),
        "the CLI retains its lease"
    );
    // A shared pool can retain an idle device while another host lives. Cleanup needs a new claim.
    let resource = format!("simulator:pool:{device}");
    match registry.claim(
        &resource,
        exact_session_host::lease::Holder::current("alert-cleanup", &app)
            .map_err(|e| e.to_string())?,
        None,
    ) {
        Ok(_claim) => {
            let list = exact_apple_tool::run(
                "xcrun",
                &exact_apple_tool::strings(&["simctl", "list", "devices", "-j"]),
            )?;
            let list: Value = serde_json::from_str(&list).unwrap();
            if let Some(d) = list["devices"]
                .as_object()
                .unwrap()
                .values()
                .flat_map(|r| r.as_array().unwrap())
                .find(|d| d["udid"] == device)
            {
                assert!(d["name"]
                    .as_str()
                    .unwrap()
                    .starts_with("exact3-session-pool-v1-"));
                if d["state"] == "Booted" {
                    exact_apple_tool::run(
                        "xcrun",
                        &exact_apple_tool::strings(&["simctl", "shutdown", &device]),
                    )?;
                }
                exact_apple_tool::run(
                    "xcrun",
                    &exact_apple_tool::strings(&["simctl", "delete", &device]),
                )?;
            }
            let after = exact_apple_tool::run(
                "xcrun",
                &exact_apple_tool::strings(&["simctl", "list", "devices", "-j"]),
            )?;
            assert!(
                !after.contains(&device),
                "cleanup retains the owned simulator"
            );
            eprintln!("CLI: authored events, presented waits and lease release pass; its idle simulator is deleted under a cleanup claim");
        }
        Err(error) => {
            assert!(
                registry
                    .list()
                    .map_err(|e| e.to_string())?
                    .iter()
                    .any(|l| l.resource == resource && l.alive),
                "{error}"
            );
            eprintln!("CLI: its lease is released; another live holder owns the pooled device");
        }
    }
    Ok(())
}
