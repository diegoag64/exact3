//! The real page through the built command line, with the same notes walk as the engine.
//! `exact close web` ends the page alone and the next verb launches it again; `exact close`
//! ends the session. Each close leaves no browser and no port.
#[path = "../../../cli/tests/support/mod.rs"]
mod schema;
#[path = "../../tests/support/walk.rs"]
mod walk;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
fn binary() -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .with_file_name("exact")
}
fn exact(app: &Path, words: &[&str]) -> Result<Value, String> {
    let output = Command::new(binary())
        .args(words)
        .arg("--json")
        .current_dir(app)
        .output()
        .map_err(|e| e.to_string())?;
    let envelope: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    eprintln!(
        "exact {} --json\n{}",
        words.join(" "),
        String::from_utf8_lossy(&output.stdout).trim()
    );
    let row = Command::new(binary())
        .args(["ops", words[0], "--json"])
        .output()
        .map_err(|e| e.to_string())?;
    let row: Value = serde_json::from_slice(&row.stdout).map_err(|e| e.to_string())?;
    let broken = schema::validate(&row["result"]["operations"][0]["output_schema"], &envelope);
    if !broken.is_empty() {
        return Err(format!("{}: {broken:?}", words.join(" ")));
    }
    Ok(envelope)
}
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        if entry.file_name() == ".exact" {
            continue;
        }
        let dest = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}
struct Cleanup(Vec<PathBuf>);
impl Drop for Cleanup {
    fn drop(&mut self) {
        for dir in &self.0 {
            let _ = exact_session::close(dir);
        }
    }
}
fn resources(dir: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join("web/resources.json")).unwrap()).unwrap()
}
fn alive(pid: &Value) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}
fn released(resources: &Value) {
    assert!(!alive(&resources["browser"]));
    assert!(
        std::net::TcpListener::bind(("127.0.0.1", resources["port"].as_u64().unwrap() as u16))
            .is_ok()
    );
}
#[test]
fn notes_cli_web() {
    assert!(Command::new(env!("CARGO"))
        .args(["build", "--quiet", "-p", "exact-cli", "--bins"])
        .status()
        .unwrap()
        .success());
    let scratch = tempfile::Builder::new()
        .prefix("exwc-")
        .tempdir_in("/tmp")
        .unwrap();
    let app = scratch.path().join("app");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes"),
        &app,
    );
    let dir = exact_session::default_dir(&app).unwrap();
    let second_dir = scratch.path().join("second");
    let _cleanup = Cleanup(vec![dir.clone(), second_dir.clone()]);
    let start = std::time::Instant::now();
    let walked = walk::expecting(&app, Some("web"), "kept");
    if walked.is_err() {
        let _ = exact_session::close(&dir);
        panic!("{walked:?}");
    }
    let inspected = exact(&app, &["inspect", "web", "row-2"]).unwrap();
    assert_eq!(inspected["verdict"], "pass");
    assert_eq!(inspected["result"]["file"], "app.contract");
    let read_colour = || {
        let words = ["style", "web", "title-1", "--property", "text_color"];
        let read = exact(&app, &words).unwrap();
        assert_eq!(read["verdict"], "pass", "{read}");
        read["result"]["value"].clone()
    };
    assert_eq!(read_colour(), "#1d4ed8ff");
    let start_edit = std::time::Instant::now();
    let edited = exact(
        &app,
        &["set-token", "web", "note.ink", "--value", "#B91C1C"],
    )
    .unwrap();
    eprintln!("command to presented colour: {:?}", start_edit.elapsed());
    assert_eq!(edited["verdict"], "pass");
    assert_eq!(edited["result"]["applied"], "kept");
    assert_eq!(read_colour(), "#b91c1cff");
    eprintln!("web CLI walk completed in {:?}", start.elapsed());
    let first = resources(&dir);
    let closed = exact(&app, &["close", "web"]).unwrap();
    assert_eq!(
        closed["result"]["closed"],
        serde_json::json!(["web"]),
        "{closed}"
    );
    released(&first);
    assert_eq!(exact(&app, &["requests"]).unwrap()["verdict"], "pass");
    assert_eq!(
        exact(&app, &["open", "web", "/"]).unwrap()["verdict"],
        "pass"
    );
    let first = resources(&dir);
    let mut second = Command::new(binary().with_file_name("exact-session"))
        .args([&app, &second_dir])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::BufRead;
    let mut ready = String::new();
    std::io::BufReader::new(second.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert_eq!(ready.trim(), "ready");
    let client = exact_session::client::Client::connect(&second_dir).unwrap();
    let answer = client
        .call(exact_session::api::Op::Host {
            host: "web".into(),
            record: serde_json::json!({"open":"/"}),
        })
        .unwrap();
    assert!(matches!(answer, exact_session::api::Answer::Host(_)));
    let other = resources(&second_dir);
    assert_ne!(first["port"], other["port"]);
    assert_ne!(first["browser"], other["browser"]);
    walk::close(&app, &dir, &["web"]).unwrap();
    released(&first);
    assert!(alive(&other["browser"]));
    exact_session::close(&second_dir).unwrap();
    assert!(second.wait().unwrap().success());
    released(&other);
    eprintln!("close and concurrent same-app sessions: distinct browsers and ports, both released");
    seeded_unregistered_web_is_refused_by_the_walk();
}

fn seeded_unregistered_web_is_refused_by_the_walk() {
    let scratch = tempfile::Builder::new()
        .prefix("exwn-")
        .tempdir_in("/tmp")
        .unwrap();
    let app = scratch.path().join("app");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes"),
        &app,
    );
    let dir = exact_session::default_dir(&app).unwrap();
    let _cleanup = Cleanup(vec![dir.clone()]);
    assert!(matches!(
        exact_session::start(&dir, exact_session::interim_for(&app, &dir)),
        Ok(exact_session::Started::New(_))
    ));
    let wrong = walk::expecting(&app, Some("web"), "kept").unwrap_err();
    assert_eq!(wrong.0, "open /");
    assert!(
        wrong.1.contains("the session holds no `web`"),
        "{}",
        wrong.1
    );
}

#[test]
fn feed_four_rows_web() {
    four_rows("feed");
}

#[test]
fn notes_four_rows_web() {
    four_rows("notes");
}

fn four_rows(name: &str) {
    assert!(Command::new(env!("CARGO"))
        .args(["build", "--quiet", "-p", "exact-cli", "--bins"])
        .status()
        .unwrap()
        .success());
    let scratch = tempfile::Builder::new()
        .prefix("ex-four-")
        .tempdir_in("/tmp")
        .unwrap();
    let app = scratch.path().join("app");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let spec = if name == "feed" {
        walk::interfaces::feed(&app, &repo.join("apps/web-fixture/feed"));
        &walk::interfaces::FEED
    } else {
        copy(&repo.join("apps/notes"), &app);
        walk::interfaces::notes(&app);
        &walk::interfaces::NOTES
    };
    let dir = exact_session::default_dir(&app).unwrap();
    let _cleanup = Cleanup(vec![dir.clone()]);
    let result = walk::interfaces::run_walk(&app, Some("web"), spec);
    eprintln!("{name} Chrome four rows: {result:?}");
    if name == "feed" {
        let (step, refusal) = result.expect_err("feed now exposes the development surface; remove the awaited refusal and run all four rows");
        assert_eq!(step, "open the entry");
        assert!(
            refusal.contains("This app has no session development surface"),
            "{refusal}"
        );
        exact(&app, &["close"]).unwrap();
    } else {
        assert_eq!(result, Ok(16));
        walk::close(&app, &dir, &["web"]).unwrap();
    }
}
