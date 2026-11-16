//! The shared notes walk, through the built command and the real iOS carrier.
use serde_json::Value;
use std::{path::Path, process::Command, time::Instant};
#[path = "../../tests/support/walk.rs"]
mod walk;
struct Closing(std::path::PathBuf, std::path::PathBuf, Vec<u8>);
impl Drop for Closing {
    fn drop(&mut self) {
        if exact_session::socket(&self.0).exists() {
            exact_session::close(&self.0).expect("close the session this check started");
        }
        if std::fs::read(&self.1).ok().as_ref() != Some(&self.2) {
            std::fs::write(&self.1, &self.2).expect("restore the design this walk edited");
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
    let _closing = Closing(
        dir.clone(),
        app.join("app.forma"),
        std::fs::read(app.join("app.forma")).unwrap(),
    );
    let transcript = exact_apple_tool::root().join("target/ios-cli-transcript.jsonl");
    std::fs::write(&transcript, "").unwrap();
    let started = Instant::now();
    let start = exact(&app, &["open", "/"]).unwrap();
    assert_eq!(start["verdict"], "pass");
    let result = walk::expecting(&app, Some("ios"), "replayed");
    let leases = exact_apple_tool::simulator::leases(&dir.join("ios"))
        .expect("read the launched host lease");
    assert_eq!(leases.len(), 1, "one lease belongs to this host");
    let device = leases[0]["device"]
        .as_str()
        .expect("the launched host records its device")
        .to_owned();
    let closed = walk::close(&app, &dir, &["ios"]);
    let trace = std::fs::read_to_string(&transcript).unwrap();
    eprintln!(
        "iOS CLI: {} processes, {:.3}s; {result:?}",
        trace.lines().count(),
        started.elapsed().as_secs_f64()
    );
    assert_eq!(closed, Ok(()));
    assert!(!exact_session::socket(&dir).exists());
    let devices = Command::new("xcrun")
        .args(["simctl", "list", "devices", "-j"])
        .output()
        .unwrap();
    assert!(devices.status.success());
    let devices: Value = serde_json::from_slice(&devices.stdout).unwrap();
    let remains = devices["devices"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|group| group.as_array().unwrap())
        .any(|d| d["udid"] == device);
    assert!(!remains, "close leaves its device {device}");
    let host_dir = dir.join("ios");
    let leases = if host_dir.exists() {
        exact_apple_tool::simulator::leases(&host_dir).unwrap()
    } else {
        vec![]
    };
    assert!(leases.is_empty(), "close leaves this session's leases");
    assert!(!dir.exists());
    eprintln!("iOS close: device {device} absent; 0 leases; host and session directories absent");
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

#[test]
#[ignore = "creates and deletes its own iOS simulator"]
fn notes_cli_token_colour() {
    let built = Command::new(env!("CARGO"))
        .args(["build", "-p", "exact-cli", "--bins"])
        .status()
        .unwrap();
    assert!(built.success());
    let app = exact_apple_tool::root().join("apps/notes");
    let dir = exact_session::default_dir(&app).unwrap();
    assert!(!exact_session::socket(&dir).exists());
    let design = app.join("app.forma");
    let original = std::fs::read(&design).unwrap();
    let _closing = Closing(dir.clone(), design.clone(), original.clone());
    for words in [
        vec!["open", "/"],
        vec!["open", "ios", "/"],
        vec!["answer", "ios", "1", "--body", "data/notes.json"],
    ] {
        assert_eq!(exact(&app, &words).unwrap()["verdict"], "pass");
    }
    let style = || {
        let answer = exact(
            &app,
            &["style", "ios", "title-1", "--property", "text_color"],
        )
        .unwrap();
        assert_eq!(answer["verdict"], "pass", "{answer}");
        answer["result"]["value"].as_str().unwrap().to_owned()
    };
    assert_eq!(style(), "#1d4ed8ff");
    let module_cache = dir
        .join("ios")
        .join(exact_session::id(&dir).unwrap())
        .join("edited/swift-cache");
    if module_cache.exists() {
        std::fs::remove_dir_all(&module_cache).unwrap();
    }
    for (cache, value, colour) in [
        ("cold", "#B91C1C", "#b91c1cff"),
        ("warm", "#1d4ed8", "#1d4ed8ff"),
    ] {
        let start = Instant::now();
        let words = ["set-token", "ios", "note.ink", "--value", value];
        let answer = exact(&app, &words).unwrap();
        assert_eq!(answer["verdict"], "pass");
        assert_eq!(answer["result"]["applied"], "replayed");
        assert_eq!(style(), colour);
        assert!(module_cache.is_dir());
        eprintln!(
            "exact {} --json => {answer}; {cache} command to UIKit colour {:.3}s",
            words.join(" "),
            start.elapsed().as_secs_f64()
        );
    }
    assert_eq!(std::fs::read(design).unwrap(), original);
    walk::close(&app, &dir, &["ios"]).unwrap();
}
