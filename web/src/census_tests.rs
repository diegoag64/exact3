use super::*;
use crate::census::Census;
use std::path::{Path, PathBuf};

fn files(path: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|s| s == "contract") {
            out.push(path);
        }
    }
}
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let dest = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &dest);
        } else {
            std::fs::copy(path, dest).unwrap();
        }
    }
}
fn options(app: &Path, out: &Path) -> Build {
    Build {
        app: app.into(),
        out: out.into(),
        development: false,
        fragment: None,
    }
}
#[test]
fn every_admitted_plan_accounts_for_every_item() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut paths = Vec::new();
    for dir in ["contract/corpus", "apps", "web/tests/fixtures"] {
        files(&root.join(dir), &mut paths);
    }
    paths.sort();
    let mut admitted = 0;
    let mut refused = BTreeMap::<String, usize>::new();
    let mut kinds = BTreeMap::<String, usize>::new();
    let mut missing = Vec::new();
    for path in &paths {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("app");
        copy(path.parent().unwrap(), &app);
        std::fs::copy(path, app.join("app.contract")).unwrap();
        if !app.join("app.json").exists() {
            std::fs::write(
                app.join("app.json"),
                r#"{"name":"Census","app":{"id":"dev.exact.census","name":"Census"}}"#,
            )
            .unwrap();
        }
        let mut census = Census::default();
        match prepare_recorded(&options(&app, &temp.path().join("out")), &mut census) {
            Ok(_) => {
                admitted += 1;
                println!("admitted: {}", path.strip_prefix(root).unwrap().display());
                for classes in census.emitted.values() {
                    for class in classes {
                        *kinds.entry(class.to_string()).or_default() += 1;
                    }
                }
            }
            Err(d) => {
                if d.message.contains("Unaccounted") {
                    missing.push(format!(
                        "{}: {}",
                        path.strip_prefix(root).unwrap().display(),
                        d.message
                    ));
                }
                *refused.entry(d.id.to_string()).or_default() += 1;
            }
        }
    }
    println!(
        "Census: {} plans; {admitted} admitted; refused {refused:?}; accounted {kinds:?}",
        paths.len()
    );
    assert!(admitted > 0);
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
#[test]
fn seeded_emitter_omissions_fail_the_same_census() {
    for (app, key) in [
        ("apps/web-fixture/counter", "handler 0"),
        ("apps/web-fixture/products", "property 2:href"),
        ("apps/web-fixture/feed", "resource 0"),
        ("apps/web-fixture/feed", "binding 16"),
    ] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let options = options(&root.join(app), &temp.path().join("out"));
        assert!(prepare_recorded(&options, &mut Census::default()).is_ok());
        let mut census = Census::default();
        census.omit = Some(key.into());
        let refusal = prepare_recorded(&options, &mut census)
            .err()
            .expect("seed must be refused");
        assert!(refusal.message.contains("Unaccounted"), "{refusal:?}");
        assert!(refusal.message.contains(key), "{refusal:?}");
        println!("seed refused: {}", refusal.message);
    }
}

#[test]
fn resource_reads_follow_transitive_resource_and_derive_inputs() {
    let plan = contract::compile("component App\n  state count = 0\n  derive input = count + 1\n  resource first = load(input) as shape string\n  resource second = load(first.length) as shape string\n  action increment\n    count = count + 1\n  view\n    button press=increment\n      text \"Add\"\n").unwrap();
    let plan = crate::plan::Plan::new(&plan);
    let second = plan
        .resources
        .iter()
        .find(|r| plan.str(r.name) == "second")
        .unwrap();
    let code = crate::active::resource_inputs(&plan, second)
        .next()
        .unwrap();
    assert!(crate::active::depends(&plan, code));
    // Without the transitive walk, this expression contains no direct slot load.
    assert!(!plan.code(code).is_empty());
}

#[test]
fn resource_multiple_handlers_require_live_projection() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut plan =
        contract::compile_path(&root.join("apps/web-fixture/feed/app.contract")).unwrap();
    let first = plan.nodes.iter().position(|n| n.handlers.len == 1).unwrap();
    let second = plan
        .nodes
        .iter()
        .enumerate()
        .find(|(i, n)| *i != first && n.handlers.len == 1)
        .unwrap()
        .0;
    plan.nodes.to_mut()[first].handlers.len = 2;
    plan.nodes.to_mut()[second].handlers.len = 0;
    let mut census = Census::default();
    census.plan(&crate::plan::Plan::new(&plan));
    for live in [false, true] {
        let d = crate::projection::project(
            &crate::projection::boot(plan.clone(), "/").unwrap(),
            &contract::compile_path_mapped(&root.join("apps/web-fixture/feed/app.contract"))
                .unwrap()
                .1,
            &root.join("apps/web-fixture/feed"),
            &[],
            &mut Census::default(),
            live,
        );
        if live {
            assert!(!d
                .expect("multiple handlers use the live event table")
                .html
                .is_empty());
        } else {
            let refusal = d
                .err()
                .expect("the single-handler projection refuses multiple handlers");
            assert!(refusal.message.contains("one handler per node"));
        }
    }
}

#[test]
fn seeded_record_two_emit_one_fails_the_handler_census() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let plan = contract::compile_path(&root.join("apps/web-fixture/feed/app.contract")).unwrap();
    let plan = crate::plan::Plan::new(&plan);
    let mut census = Census::default();
    census.plan(&plan);
    for id in 0..plan.handlers.len() {
        census.record(format!("handler {id}"), "script");
    }
    assert!(census.handler_count(&plan, plan.handlers.len()).is_ok());
    let refusal = census.handler_count(&plan, 1).unwrap_err();
    assert!(
        refusal.contains("1 emitted, 2 recorded, 2 planned"),
        "{refusal}"
    );
    println!("seed refused: {refusal}");
}
