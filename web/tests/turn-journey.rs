use std::path::{Path, PathBuf};

#[test]
fn journey_publications() {
    publish("turn-journey", "EXACT_JOURNEY_OUTPUT");
}

#[test]
fn delivery_publications() {
    publish("delivery-turn", "EXACT_DELIVERY_OUTPUT");
}

#[test]
fn delivery_outlet_publications() {
    let source = include_str!("../../apps/web-fixture/delivery-turn/app.contract");
    let key = "main navigationKey=`${top(nav).id}`";
    assert_eq!(source.matches(key).count(), 1);
    let source = source.replace(
        key,
        "main navigationKey=(pending(answer) ? `${top(nav).id}` : \"0\")",
    );
    delivery_variant(&source, "EXACT_DELIVERY_OUTLET_OUTPUT");
}

#[test]
fn delivery_covered_publications() {
    delivery_variant(
        include_str!("fixtures/delivery-covered.contract"),
        "EXACT_DELIVERY_COVERED_OUTPUT",
    );
}

fn delivery_variant(source: &str, output: &str) {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(app.path().join("app.contract"), source).unwrap();
    std::fs::write(
        app.path().join("app.json"),
        include_str!("../../apps/web-fixture/delivery-turn/app.json"),
    )
    .unwrap();
    publish_app(app.path(), output);
}

fn publish(fixture: &str, output: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    publish_app(&root.join("apps/web-fixture").join(fixture), output);
}

fn publish_app(app: &Path, output: &str) {
    let temp = tempfile::tempdir().unwrap();
    let out = std::env::var_os(output)
        .map(PathBuf::from)
        .unwrap_or_else(|| temp.path().into());
    for (mode, development) in [("release", false), ("development", true)] {
        let dest = out.join(mode);
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.into(),
            out: dest.clone(),
            development,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{mode}: {:?}", result.findings);
        let html = std::fs::read_to_string(dest.join("index.html")).unwrap();
        assert_eq!(html.contains("r.turnWork=$work;"), development);
    }
}
