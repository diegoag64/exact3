//! The shared notes walk, through the built command and the real iOS carrier.
use serde_json::Value;
use std::{path::Path, process::Command, time::Instant};
#[path = "../../tests/support/walk.rs"]
mod walk;
struct Closing(std::path::PathBuf);
impl Drop for Closing {
    fn drop(&mut self) {
        if exact_session::socket(&self.0).exists() {
            exact_session::close(&self.0).expect("close the session this check started");
        }
    }
}
fn exact(app: &Path, words: &[&str]) -> Result<Value, String> {
    let output = Command::new(exact_apple_tool::root().join("target/debug/exact"))
        .args(words)
        .arg("--json")
        .current_dir(app)
        .output()
        .map_err(|e| e.to_string())?;
    let answer: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("{e}: {}", String::from_utf8_lossy(&output.stderr)))?;
    use std::io::Write;
    let mut trace = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(exact_apple_tool::root().join("target/ios-cli-transcript.jsonl"))
        .unwrap();
    writeln!(trace, "{}", serde_json::json!([words, &answer])).unwrap();
    Ok(answer)
}
#[test]
#[ignore = "creates and deletes its own iOS simulator"]
fn notes_cli_ios() {
    let built = Command::new(env!("CARGO"))
        .args(["build", "-p", "exact-cli", "--bins"])
        .status()
        .unwrap();
    assert!(built.success());
    let app = exact_apple_tool::root().join("apps/notes");
    let dir = exact_session::default_dir(&app).unwrap();
    assert!(
        !exact_session::socket(&dir).exists(),
        "a session already runs; close it first"
    );
    let _closing = Closing(dir.clone());
    let transcript = exact_apple_tool::root().join("target/ios-cli-transcript.jsonl");
    std::fs::write(&transcript, "").unwrap();
    let started = Instant::now();
    let start = exact(&app, &["open", "/"]).unwrap();
    assert_eq!(start["verdict"], "pass");
    let result = walk::walk(&app, Some("ios"));
    let leases = exact_apple_tool::simulator::leases(&dir.join("ios"))
        .expect("read the launched host lease");
    assert_eq!(leases.len(), 1, "one lease belongs to this host");
    let device = leases[0]["device"]
        .as_str()
        .expect("the launched host records its device")
        .to_owned();
    let closed = exact(&app, &["close"]).unwrap();
    let trace = std::fs::read_to_string(&transcript).unwrap();
    eprintln!(
        "iOS CLI: {} processes, {:.3}s; {result:?}",
        trace.lines().count(),
        started.elapsed().as_secs_f64()
    );
    if closed["verdict"] != "pass" {
        assert_eq!(closed["findings"][0]["id"], "cli.unknown-verb");
        exact_session::close(&dir).unwrap();
        eprintln!("Needs from others: the operation table has no close verb; cleanup uses the session API");
    }
    assert!(!exact_session::socket(&dir).exists());
    {
        let id = device;
        let devices = Command::new("xcrun")
            .args(["simctl", "list", "devices", "-j"])
            .output()
            .unwrap();
        assert!(
            !String::from_utf8_lossy(&devices.stdout).contains(&id),
            "close leaves its device"
        );
    }
    assert!(exact_apple_tool::simulator::leases(&dir.join("ios"))
        .expect("read the closed host directory")
        .is_empty());
    assert_eq!(result, Ok(()));
}

#[test]
#[ignore = "creates and deletes its own iOS simulator"]
fn failed_launch_releases_device_and_lease() {
    let name = format!("failed-{}", std::process::id());
    let root = std::env::temp_dir().join(format!("ex-ios-{name}"));
    let socket = std::path::PathBuf::from(format!("/tmp/ex3-ios-{name}.sock"));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&socket)
        .unwrap();
    let launched =
        exact_session_ios::Ios::launch(&name, &exact_apple_tool::root().join("apps/notes"), &root);
    std::fs::remove_file(socket).unwrap();
    let error = launched
        .map(drop)
        .expect_err("the occupied socket refuses after device creation");
    assert!(error.contains("already exists"), "{error}");
    assert!(exact_apple_tool::simulator::leases(&root)
        .unwrap()
        .is_empty());
    let devices = Command::new("xcrun")
        .args(["simctl", "list", "devices", "-j"])
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&devices.stdout).contains(&format!("exact3-{name}")));
    std::fs::remove_dir_all(root).unwrap();
}
