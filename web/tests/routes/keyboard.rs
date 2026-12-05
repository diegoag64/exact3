//! A pressable on the web is the platform's button: Tab reaches it in the scene's focus order,
//! Enter and Space activate it, a disabled one is skipped and inert, and the accessibility tree
//! gives it the scene's role and name (LLP 1172.023.000 §1 and R8; LLP 1172.011 E6).
//! The runner and the scene define order and eligibility; the browser defines what a native
//! button does, recorded from a plain page built from the same scene nodes.
use super::generate::root;
use exact_kernel::{Kernel, PropId};
use exact_runner::{Outcome, Response, Runner};
use exact_scene::{flag, walk, Facts, Producer, Snapshot};
use serde_json::{json, Value};
use std::path::Path;

/// Each publication the comparison reads, the state it opens, and the replies that reach it.
const CASES: &[(&str, &str, &str)] = &[
    ("notes-list", "apps/notes", "/"),
    ("notes-detail", "apps/notes", "/notes/1"),
    ("notes-not-found", "apps/notes", "/unknown"),
    ("routes-home", "apps/web-fixture/routes", "/"),
    ("routes-item", "apps/web-fixture/routes", "/items/a"),
    ("saves", "apps/web-fixture/saves", "/"),
];

fn replies() -> Value {
    json!({
        "https://notes.example/notes": [{"id":1,"title":"One"},{"id":2,"title":"Two"}],
        "https://notes.example/notes/1": {"id":1,"title":"One"},
        "https://routes.example/items/a": {"id":"a","title":"Item A"},
        "https://feed.example/notes": [{"id":"a","title":"First"}],
    })
}

/// The runner settled at `entry` with every request answered from [`replies`], and the scene
/// walked from it with the router's visits.
fn expected(name: &str, app: &str, entry: &str, site: &Path) -> Value {
    let plan = contract::compile_path(&root().join(app).join("app.contract")).unwrap();
    let mut runner = Runner::boot(
        plan,
        (),
        Kernel::with_monospace(),
        Default::default(),
        entry,
    )
    .unwrap();
    let (answers, mut visits) = (replies(), vec![]);
    loop {
        if let Some(change) = runner.take_router_change() {
            visits = change.visits;
        }
        let requests = runner.take_requests();
        if requests.is_empty() {
            break;
        }
        for w in requests {
            let body = answers
                .get(&w.request.url)
                .unwrap_or_else(|| panic!("{name}: no reply for {}", w.request.url));
            let response = Response {
                status: 200,
                headers: vec![],
                body: body.to_string().into_bytes(),
            };
            runner
                .fulfill(w.ticket, Outcome::Response(response))
                .unwrap();
        }
    }
    let tables = walk(
        runner.kernel(),
        &Facts {
            visits: &visits,
            ..Facts::default()
        },
    )
    .unwrap();
    let mut scene = Snapshot::default();
    scene
        .apply(&Producer::new(1, 1).unwrap().next(tables).unwrap().unwrap())
        .unwrap();
    let kernel = runner.kernel();
    let id = |node: u32| {
        let props = &kernel.node(node).unwrap().props;
        let id = props.str(PropId::TestId);
        id.unwrap_or_else(|| panic!("{name}: node {node} takes input with no testId; give it one"))
            .to_owned()
    };
    let flags = |node: u32| scene.item(node).unwrap().node.flags;
    let takes = |node: u32| flags(node) & (flag::PRESSABLE | flag::FOCUSABLE) != 0;
    let focus: Vec<_> = scene
        .reading_order()
        .into_iter()
        .filter(|&n| flags(n) & flag::FOCUSABLE != 0 && flags(n) & flag::DISABLED == 0)
        .map(id)
        .collect();
    let nodes: Vec<_> = scene.all_reading_order().into_iter().filter(|&n| takes(n)).map(|n| {
        let role = format!("{:?}", scene.role(n).unwrap()).to_lowercase();
        json!({"id": id(n), "role": role, "name": scene.name(n).unwrap_or_default(),
            "pressable": flags(n) & flag::PRESSABLE != 0, "disabled": flags(n) & flag::DISABLED != 0,
            "inert": scene.inert(n)})
    }).collect();
    assert!(
        nodes.iter().any(|n| n["pressable"] == true),
        "{name}: the state holds no pressable"
    );
    json!({"name": name, "subject": app, "site": site, "entry": entry,
        "replies": answers, "focus": focus, "nodes": nodes})
}

/// Development publications of each subject, built once into `dir`.
fn publications(dir: &Path) -> Vec<Value> {
    let mut built = std::collections::BTreeMap::new();
    CASES
        .iter()
        .map(|&(name, app, entry)| {
            let site = built.entry(app).or_insert_with(|| {
                let out = dir.join(app.replace('/', "-"));
                let result = exact_static_web::build(&exact_static_web::Build {
                    app: root().join(app),
                    out: out.clone(),
                    development: true,
                    fragment: None,
                });
                assert_eq!(result.exit_code, 0, "{app}: {:?}", result.findings);
                out
            });
            expected(name, app, entry, site)
        })
        .collect()
}

/// Seeds: each mutates the emitted pressable, and is judged through the same comparison.
/// (name, the case that judges it, replacements in every document)
type Seed<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);
const SEEDS: &[Seed<'static>] = &[
    (
        "not-focusable",
        "notes-list",
        &[(
            "{tag:'button',key:'n2'+k,attrs:{type:\"button\",",
            "{tag:'div',key:'n2'+k,attrs:{",
        )],
    ),
    (
        "tabindex-reorders",
        "routes-home",
        &[(
            "'data-testid':\"open\"",
            "tabindex:\"1\",'data-testid':\"open\"",
        )],
    ),
    (
        "click-without-keys",
        "notes-list",
        &[(
            "{tag:'button',key:'n2'+k,attrs:{type:\"button\",",
            "{tag:'a',key:'n2'+k,attrs:{role:\"button\",",
        )],
    ),
    (
        "disabled-activates",
        "routes-home",
        &[
            (
                "disabled:\"\",'data-testid':\"unavailable\"",
                "'data-testid':\"unavailable\"",
            ),
            (
                " disabled data-testid=\"unavailable\"",
                " data-testid=\"unavailable\"",
            ),
        ],
    ),
];

fn seeded(dir: &Path, cases: &[Value]) -> Value {
    let mut out = serde_json::Map::new();
    for &(seed, name, edits) in SEEDS {
        let case = cases.iter().find(|c| c["name"] == name).unwrap();
        let (site, mutant) = (
            Path::new(case["site"].as_str().unwrap()),
            dir.join(format!("seed-{seed}")),
        );
        copy(site, &mutant);
        for (from, to) in edits {
            let changed = rewrite(&mutant, seed, from, to);
            assert!(changed, "seed {seed} needs {from:?}");
        }
        out.insert(seed.into(), json!({"case": name, "site": mutant}));
    }
    Value::Object(out)
}

/// Replaces `from` in every document under `dir`; whether any changed.
fn rewrite(dir: &Path, seed: &str, from: &str, to: &str) -> bool {
    let mut changed = false;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            changed |= rewrite(&path, seed, from, to);
        } else if path.extension().is_some_and(|e| e == "html") {
            let text = std::fs::read_to_string(&path).unwrap();
            let count = text.matches(from).count();
            assert!(count <= 1, "seed {seed} repeats {from:?} in {path:?}");
            changed |= count == 1;
            std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
        }
    }
    changed
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to.join(entry.file_name()));
        } else {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

#[test]
fn seeded_keyboard_hostless_comparison() {
    compare(false, true);
}

#[test]
#[ignore = "Chrome keyboard comparison and its seeds run hourly"]
fn routes_emitted_comparison_awaits_url_lowering_keyboard() {
    compare(true, true);
}

/// Writes the comparison's input and runs one carrier over it.
fn compare(browser: bool, seeds: bool) {
    let dir = tempfile::tempdir().unwrap();
    let cases = publications(dir.path());
    let seeds = if seeds {
        seeded(dir.path(), &cases)
    } else {
        json!({})
    };
    let file = dir.path().join("keyboard.json");
    std::fs::write(
        &file,
        serde_json::to_vec(&json!({"cases": cases, "seeds": seeds})).unwrap(),
    )
    .unwrap();
    let status = if browser {
        std::process::Command::new("bun")
            .args([
                "test",
                "web/tests/routes/browser.test.mjs",
                "--test-name-pattern",
                "^keyboard comparison in Chrome$",
            ])
            .env("EXACT_KEYBOARD", &file)
            .current_dir(root())
            .status()
    } else {
        std::process::Command::new("bun")
            .arg("web/tests/keyboard-hostless.mjs")
            .arg(&file)
            .current_dir(root())
            .status()
    };
    assert!(
        status.unwrap().success(),
        "the keyboard comparison disagrees; see its report above"
    );
}
