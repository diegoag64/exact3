//! The real simulator leg of handle opens, including warm stage timings and contention.
mod support;
use exact_session::{
    api::{Answer, Op},
    client::Client,
};
use serde_json::{json, Value};
use std::{
    io::BufRead,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
fn exact(app: &Path, words: &[&str]) -> Value {
    support::exact(app, words).unwrap()
}
fn answer(value: &Value) -> Value {
    json!([
        value["result"],
        value["findings"],
        value["verdict"],
        value["exit_code"]
    ])
}
#[test]
#[ignore = "creates and deletes dedicated iOS simulators"]
fn hourly_notes_and_hello_handle_opens() {
    let scratch = support::Scratch::new("ios-handles");
    support::exact_binary();
    for name in ["notes", "hello"] {
        let app = scratch.0.join(name);
        exact_session::copy_app(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../apps")
                .join(name),
            &app,
        )
        .unwrap();
        assert_eq!(exact(&app, &["open", "/"])["verdict"], "pass");
        let blocking = exact(&app, &["open", "ios", "/"]);
        assert_eq!(blocking["verdict"], "pass", "{blocking}");
        assert_eq!(exact(&app, &["close", "ios"])["verdict"], "pass");
        let dir = exact_session::default_dir(&app).unwrap();
        let client = Client::connect(&dir).unwrap();
        let start = Instant::now();
        let opened = exact(&app, &["open", "ios", "/", "--handle"]);
        let returned = start.elapsed();
        assert!(
            returned < Duration::from_millis(200),
            "{returned:?}: {opened}"
        );
        let handle = opened["result"]["handle"]["handle"].as_str().unwrap();
        let miss = exact(&app, &["wait", handle, "--within", "1"]);
        assert_eq!(miss["findings"][0]["id"], "session.wait-missed", "{miss}");
        let message = miss["findings"][0]["message"].as_str().unwrap();
        assert!(!message.contains("compile"), "{miss}");
        assert!(
            ["bundle assembly", "simulator boot", "install", "launch"]
                .iter()
                .any(|stage| message.contains(stage)),
            "{miss}"
        );
        let busy = exact(&app, &["show", "ios", "title"]);
        assert!(
            busy["findings"][0]["message"]
                .as_str()
                .unwrap()
                .contains(handle),
            "{busy}"
        );
        let mut stages = std::collections::BTreeMap::new();
        let mut device = None;
        let mut contended = false;
        loop {
            let listing = exact(&app, &["handles"]);
            let info = listing["result"]["handles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["handle"] == handle)
                .unwrap();
            stages.insert(
                info["stage"].as_str().unwrap().to_owned(),
                info["stage_elapsed_ms"].as_u64().unwrap(),
            );
            let leases = exact(&app, &["leases"]);
            let holder = leases["result"]["leases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|l| {
                    l["resource"]
                        == format!("simulator:{}", dir.file_name().unwrap().to_str().unwrap())
                });
            if let Some(lease) = holder {
                assert_eq!(
                    lease["holder"]["app"],
                    app.canonicalize().unwrap().display().to_string()
                );
                if !contended {
                    let other = scratch.0.join("other").join(dir.file_name().unwrap());
                    let mut child =
                        Command::new(support::exact_binary().with_file_name("exact-session"))
                            .args([&app, &other])
                            .stdout(Stdio::piped())
                            .spawn()
                            .unwrap();
                    let mut ready = String::new();
                    std::io::BufReader::new(child.stdout.take().unwrap())
                        .read_line(&mut ready)
                        .unwrap();
                    assert_eq!(ready.trim(), "ready");
                    let other_client = Client::connect(&other).unwrap();
                    let Answer::Handle(other_handle) = other_client
                        .call(Op::StartOpen {
                            host: "ios".into(),
                            url: "/".into(),
                        })
                        .unwrap()
                    else {
                        panic!("no handle")
                    };
                    let refused = other_client
                        .call(Op::WaitHandle {
                            handle: other_handle.handle,
                            within_ms: 30000,
                        })
                        .unwrap();
                    exact_session::close(&other).unwrap();
                    assert!(child.wait().unwrap().success());
                    let Answer::OpenDone(refused) = refused else {
                        panic!("no verdict")
                    };
                    assert!(
                        refused.findings.iter().any(|d| d
                            .message
                            .contains(lease["holder"]["session"].as_str().unwrap())
                            && d.message.contains("held by session")),
                        "{refused:?}"
                    );
                    contended = true;
                }
            }
            if let Ok(bytes) = std::fs::read(
                dir.join("ios")
                    .join(dir.file_name().unwrap())
                    .join("lease.json"),
            ) {
                let lease: Value = serde_json::from_slice(&bytes).unwrap();
                if let Some(id) = lease["device"].as_str() {
                    device = Some(id.to_owned());
                }
            }
            if info["state"] != "running" {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(300), "open timeout");
            std::thread::sleep(Duration::from_millis(5));
        }
        let done = exact(&app, &["wait", handle, "--within", "1000"]);
        assert_eq!(answer(&done), answer(&blocking), "{done}");
        assert!(contended);
        assert!(!stages.contains_key("compile"), "{stages:?}");
        for stage in [
            "bundle assembly",
            "simulator boot",
            "install",
            "launch",
            "first scene",
        ] {
            assert!(stages.contains_key(stage), "{stages:?}");
        }
        let Answer::Handles(stored) = client.call(Op::Handles).unwrap() else {
            panic!("no handles")
        };
        eprintln!(
            "{name}: handle {} ms; warm stages (ms) {stages:?}; stored {} handles",
            returned.as_millis(),
            stored.len()
        );
        assert_eq!(exact(&app, &["close"])["verdict"], "pass");
        let devices = Command::new("xcrun")
            .args(["simctl", "list", "devices", "-j"])
            .output()
            .unwrap();
        let device = device.expect("the owned simulator is recorded");
        assert!(
            !String::from_utf8_lossy(&devices.stdout).contains(&device),
            "the owned simulator remains"
        );
    }
}
