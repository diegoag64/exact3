use layout_protocol::{migration, rewrite};
use std::path::{Path, PathBuf};

#[test]
fn every_app_is_reported_and_its_source_rewrite_keeps_every_box() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let reading = migration::reading(&root).unwrap();
    assert_eq!(
        reading["apps"].as_array().unwrap().len(),
        migration::apps(&root.join("apps")).unwrap().len()
    );
    let failures: Vec<_> = reading["apps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| {
            r["status"] != "measured"
                || r["after_rewrite"] != 0
                || r["source_rewrite"]["moved"] != 0
        })
        .collect();
    println!("{} apps; {} visible solver boxes; {} move ({}%); {} remain after plan rewrite; {} source failures",reading["apps"].as_array().unwrap().len(),reading["boxes"],reading["moved"],reading["moved_percent"],reading["after_rewrite"],failures.len());
    assert!(reading["boxes"].as_u64().unwrap() > 0);
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn omitting_source_rows_is_refused_by_the_same_layout_comparison() {
    let app = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/layout-protocol-output/rewrite-fixture-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Example","app":{"id":"dev.exact.rewrite","name":"Example"}}"#,
    )
    .unwrap();
    std::fs::write(app.join("app.contract"),"component A\n  view\n    column width=200\n      view width=100 padding=20\n        text \"A phrase\"\n").unwrap();
    let p = contract::compile_path(&app.join("app.contract")).unwrap();
    let measured = migration::measure(p.clone(), &["/".into()]).unwrap();
    assert!(measured["moved"].as_u64().unwrap() > 0);
    let control = rewrite::source(&app, &p, &measured, false).unwrap();
    let seed = rewrite::source(&app, &p, &measured, true).unwrap();
    println!(
        "source restoration: control {}, omitted-row seed {} moved boxes",
        control["moved"], seed["moved"]
    );
    assert_eq!(control["moved"], 0);
    assert!(seed["moved"].as_u64().unwrap() > 0);
}
