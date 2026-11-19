//! Handle measurements read stage boundaries and the UIKit text exposed by the resident.
#[path = "../../../tools/browser/cargo.rs"]
mod tools;
use serde_json::{json, Value};
#[path = "support/load.rs"]
mod load;
#[path = "../../../apple/tool/tests/resident/stages.rs"]
mod stages;
use stages::warm_failures;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

fn exact(app: &Path, words: &[&str]) -> Value {
    let output = Command::new(tools::tool(
        &exact_apple_tool::root(),
        "exact",
        &["-p", "exact-cli", "--bins"],
    ))
    .args(words)
    .arg("--json")
    .current_dir(app)
    .output()
    .unwrap();
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success(), "{words:?}: {value}");
    value
}
struct Closing(PathBuf);
impl Drop for Closing {
    fn drop(&mut self) {
        let _ = Command::new(tools::tool(
            &exact_apple_tool::root(),
            "exact",
            &["-p", "exact-cli", "--bins"],
        ))
        .args(["close", "--json"])
        .current_dir(&self.0)
        .output();
    }
}
fn open(app: &Path, warm: bool) -> Value {
    let dir = exact_session::default_dir(app).unwrap();
    let began_at_ms = exact_session_host::lease::now_ms();
    let before = load::load();
    let started = Instant::now();
    let opened = exact(app, &["open", "ios", "/", "--handle"]);
    let handle = opened["result"]["handle"]["handle"]
        .as_str()
        .unwrap()
        .to_owned();
    let cloned = app.to_path_buf();
    let waiter =
        std::thread::spawn(move || exact(&cloned, &["wait", &handle, "--within", "120000"]));
    let mut stages = Vec::new();
    while !waiter.is_finished() {
        if let Ok(stage) = exact_session_host::stage::read(&dir.join("ios")) {
            let value = json!({"name":stage.name,"started_at_ms":stage.started_at_ms});
            if stages.last() != Some(&value) {
                stages.push(value);
            }
        }
        assert!(started.elapsed() < Duration::from_secs(180), "open timeout");
        std::thread::sleep(Duration::from_millis(1));
    }
    let verdict = waiter.join().unwrap();
    let total_ms = started.elapsed().as_millis();
    let after = load::load();
    let at = if after.one_minute > before.one_minute {
        after
    } else {
        before
    };
    let bound_ms = load::bound_ms(3000, at);
    if warm {
        assert!(
            warm_failures(&stages).is_empty(),
            "{:?}",
            warm_failures(&stages)
        );
        assert!(
            !stages.iter().any(|s| s["name"]
                .as_str()
                .is_some_and(|s| s.starts_with("simulator boot"))),
            "pooled warm open boots: {stages:?}"
        );
        assert!(
            total_ms < bound_ms,
            "pooled warm open {total_ms} ms exceeds {bound_ms} ms at load {at:?}"
        );
    }
    json!({"total_ms":total_ms,"bound_ms":bound_ms,"load":at.one_minute,"cores":at.cores,"began_at_ms":began_at_ms,"completed_at_ms":exact_session_host::lease::now_ms(),"stages":stages,"verdict":verdict})
}

#[test]
#[ignore = "builds the CLI and creates and deletes dedicated simulator devices"]
fn warm_handle_opens_have_no_compile_and_show_the_current_app() {
    let _ = tools::tool(
        &exact_apple_tool::root(),
        "exact",
        &["-p", "exact-cli", "--bins"],
    );
    let root = exact_apple_tool::root();
    let out = root.join(format!("target/prebuilt-handles-{}", std::process::id()));
    let keeper = out.join("keeper-app");
    exact_session::copy_app(&root.join("apps/hello"), &keeper).unwrap();
    // One live holder keeps the machine pool available between independent sessions.
    let _keeper = exact_session_ios::Ios::launch(
        &format!("prebuilt-keeper-{}", std::process::id()),
        &keeper,
        &out.join("keeper"),
    )
    .unwrap();
    let mut readings = Vec::new();
    for name in ["hello", "notes", "external"] {
        let app = out.join(name);
        exact_session::copy_app(
            &root.join(format!(
                "apps/{}",
                if name == "external" { "hello" } else { name }
            )),
            &app,
        )
        .unwrap();
        if name == "external" {
            fs::write(
                app.join("app.json"),
                json!({"app":{"id":"com.exact.outside","name":"Outside & development"}})
                    .to_string(),
            )
            .unwrap();
            fs::write(
                app.join("app.contract"),
                "component Outside\n  view\n    text \"First outside plan\" testId=\"outside\"\n",
            )
            .unwrap();
        }
        exact(&app, &["open", "/"]);
        let _closing = Closing(app.clone());
        // The cold leg uses the real compiler, SDK, signer and simulator.
        if name == "hello" {
            let cold = open(&app, false);
            eprintln!("{name} first open: {cold}");
            exact(&app, &["close", "ios"]);
        }
        for index in 0..3 {
            if name == "external" {
                fs::write(app.join("app.contract"), format!("component Outside\n  view\n    text \"Outside plan {index}\" testId=\"outside\"\n")).unwrap();
            }
            let reading = open(&app, true);
            if name == "external" {
                let shown = exact(&app, &["show", "ios", "outside"]);
                assert_eq!(
                    shown["result"]["texts"],
                    json!([format!("Outside plan {index}")])
                );
            }
            eprintln!("{name} warm {index}: {reading}");
            readings.push(json!({"app":name,"iteration":index,"reading":reading}));
            exact(&app, &["close", "ios"]);
        }
    }
    fs::write(
        out.join("readings.json"),
        serde_json::to_vec_pretty(&readings).unwrap(),
    )
    .unwrap();
}
