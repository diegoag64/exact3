//! One run of `exact fix` over every way a file can end: it fits, its
//! directory is read-only, it has a second hard link, it is a FIFO, it is
//! missing, it is a directory, its bytes are stale, its edit needs a reader;
//! and a command fix sits under a consequence. The binary runs under a
//! deadline, so opening the FIFO would fail the test rather than hang it.

#![cfg(unix)]

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use support::Scratch;

const BLUE: &str = "colour = blue\n";

fn edit_fix(file: &str, content: &str, applicability: &str) -> Value {
    json!({ "title": format!("Edit {file}"), "applicability": applicability,
            "action": { "kind": "edit", "files": [{
                "file": file, "revision": exact_diag::revision(content.as_bytes()),
                "replacements": [{ "start": 9, "end": 13, "text": "green" }] }] } })
}

fn record(id: &str, severity: &str, fixes: Vec<Value>, consequences: Vec<Value>) -> Value {
    json!({ "id": id, "class": "finding", "severity": severity, "message": "m", "range": null,
            "lost": null, "expected": null, "actual": null, "related": [], "host_fact": null,
            "fixes": fixes, "doc": "d", "consequences": consequences })
}

/// Every entry under `dir`: a regular file's bytes, a link's target, or the
/// kind of anything else. Nothing but a regular file is opened.
fn snapshot(dir: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().display().to_string();
            let t = std::fs::symlink_metadata(&path).unwrap().file_type();
            let value = if t.is_dir() {
                walk(root, &path, out);
                "<directory>".to_string()
            } else if t.is_file() {
                std::fs::read_to_string(&path).unwrap()
            } else {
                "<other>".to_string()
            };
            out.insert(name, value);
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// Runs `exact` in `dir`, killing it and failing if it runs past 5 s.
fn exact(dir: &Path, args: &[&str]) -> (i32, Value) {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "fix-scenario-{}-{}.json",
        std::process::id(),
        args.len()
    ));
    let mut child = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(args)
        .current_dir(dir)
        .stdout(std::fs::File::create(&out).unwrap())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(5) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("`exact {}` was still running after 5 s", args.join(" "));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let envelope = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    let _ = std::fs::remove_file(out);
    (status.code().expect("exited"), envelope)
}

/// Each item as (record, outcome, reason id).
fn items(e: &Value) -> Vec<(String, String, Option<String>)> {
    let items = e["result"]["items"].as_array().unwrap().iter();
    items
        .map(|i| {
            let s = |v: &Value| v.as_str().map(str::to_string);
            (
                s(&i["record"]).unwrap(),
                s(&i["outcome"]).unwrap(),
                s(&i["reason"]["id"]),
            )
        })
        .collect()
}

/// The items grouped by file and outcome, in order of first appearance, as
/// the file rows should be.
fn group_by(e: &Value) -> Vec<Value> {
    let mut rows: Vec<Value> = Vec::new();
    for i in e["result"]["items"].as_array().unwrap() {
        let key = |r: &Value| {
            r["path"] == i["file"] && r["outcome"] == i["outcome"] && r["reason"] == i["reason"]
        };
        match rows.iter_mut().find(|r| key(r)) {
            Some(r) => r["items"] = json!(r["items"].as_u64().unwrap() + 1),
            None => rows.push(json!({ "path": i["file"], "outcome": i["outcome"],
                                      "reason": i["reason"], "items": 1 })),
        }
    }
    rows
}

#[test]
fn one_run_decides_every_file_on_its_own() {
    use std::os::unix::fs::PermissionsExt;
    let machine = |file: &str, content: &str| {
        record(
            file,
            "error",
            vec![edit_fix(file, content, "machine-applicable")],
            vec![],
        )
    };
    let help = json!({ "title": "Read the help", "applicability": "possibly-wrong",
                       "action": { "kind": "command", "argv": ["exact", "help", "fix"] } });
    let records = json!([
        record(
            "a.txt",
            "error",
            vec![edit_fix("a.txt", BLUE, "machine-applicable")],
            vec![record("a.cause", "warning", vec![help], vec![])],
        ),
        machine("b/two.txt", BLUE),
        machine("linked.txt", BLUE),
        machine("fifo", BLUE),
        machine("missing.txt", BLUE),
        machine("dir", BLUE),
        machine("stale.txt", BLUE),
        record(
            "other.txt",
            "error",
            vec![edit_fix("other.txt", BLUE, "possibly-wrong")],
            vec![]
        ),
    ]);
    let records = serde_json::to_vec(&records).unwrap();
    let s = Scratch::new(&[
        ("records.json", &records),
        ("a.txt", BLUE.as_bytes()),
        ("b/two.txt", BLUE.as_bytes()),
        ("linked.txt", BLUE.as_bytes()),
        ("stale.txt", b"colour = red\n"),
        ("other.txt", BLUE.as_bytes()),
        ("dir/inside.txt", BLUE.as_bytes()),
    ]);
    std::fs::hard_link(s.0.join("linked.txt"), s.0.join("linked-too.txt")).unwrap();
    let made = Command::new("mkfifo")
        .arg(s.0.join("fifo"))
        .status()
        .unwrap();
    assert!(made.success());
    let b = s.0.join("b");
    std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o555)).unwrap();
    let before = snapshot(&s.0);

    let (dry_code, dry) = exact(&s.0, &["fix", "records.json", "--dry-run", "--json"]);
    let after_dry = snapshot(&s.0);
    let (code, e) = exact(&s.0, &["fix", "records.json", "--json"]);
    let after = snapshot(&s.0);
    std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(after_dry, before, "a dry run changes no file");
    let mut expected = before.clone();
    expected.insert("a.txt".into(), "colour = green\n".into());
    assert_eq!(after, expected, "only a.txt is rewritten");

    let reason = |id: &str| Some(id.to_string());
    let want = [
        ("a.txt", "applied", None),
        ("b/two.txt", "failed", reason("fix.io-failed")),
        ("linked.txt", "skipped", reason("fix.io-failed")),
        ("fifo", "skipped", reason("fix.io-failed")),
        ("missing.txt", "skipped", reason("fix.io-failed")),
        ("dir", "skipped", reason("fix.io-failed")),
        ("stale.txt", "skipped", reason("fix.stale-revision")),
        ("other.txt", "skipped", reason("fix.not-machine-applicable")),
    ];
    let want: Vec<_> = want
        .iter()
        .map(|(r, o, id)| (r.to_string(), o.to_string(), id.clone()))
        .collect();
    assert_eq!(items(&e), want, "every edit is one item with one outcome");
    assert_eq!(e["result"]["files"], json!(group_by(&e)));
    assert_eq!(
        e["result"]["counts"],
        json!({ "applied": 1, "would_apply": 0, "skipped": 6, "failed": 1 })
    );
    let next = e["next"].as_array().unwrap();
    assert!(
        next.iter()
            .any(|n| n["argv"] == json!(["exact", "help", "fix"])
                && n["applicability"] == "possibly-wrong"),
        "{next:#?}"
    );
    assert_eq!(e["findings"].as_array().unwrap().len(), 7);
    assert_eq!(
        (e["verdict"].as_str(), e["exit_code"].as_i64()),
        (Some("findings"), Some(1))
    );
    assert_eq!(code, 1);

    let rehearsed: Vec<_> = want
        .iter()
        .map(|(r, o, id)| {
            let o = if o == "applied" { "would-apply" } else { o };
            (r.clone(), o.to_string(), id.clone())
        })
        .collect();
    assert_eq!(items(&dry), rehearsed, "would-apply exactly where applied");
    assert_eq!(dry["result"]["files"], json!(group_by(&dry)));
    assert_eq!((dry["verdict"].as_str(), dry_code), (Some("findings"), 1));
}
