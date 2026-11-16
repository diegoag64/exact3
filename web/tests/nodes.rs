use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}
fn page(app: &Path) -> String {
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("site");
    let result = exact_static_web::build(&exact_static_web::Build {
        app: app.into(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{app:?}: {:?}", result.findings);
    std::fs::read_to_string(out.join("index.html")).unwrap()
}

#[test]
fn nodes_vectors_images_and_properties_publish_without_script() {
    let html = page(&root().join("apps/web-fixture/nodes"));
    assert!(!html.contains("<script"));
    assert!(html.contains("<svg"));
    assert!(html.contains("<img"));
    assert!(html.contains("aria-controls=\"target\""));
}

#[test]
fn nodes_release_pages_retain_exact_bytes() {
    let pages: serde_json::Value = ["hello", "notes", "web-fixture/products", "web-fixture/feed"]
        .into_iter()
        .map(|name| {
            (
                name.to_string(),
                serde_json::Value::String(page(&root().join(format!("apps/{name}")))),
            )
        })
        .collect::<serde_json::Map<_, _>>()
        .into();
    let path = root().join("web/tests/nodes-pages.json");
    if std::env::var_os("EXACT_NODES_BASELINE").is_some() {
        std::fs::write(&path, serde_json::to_vec_pretty(&pages).unwrap()).unwrap();
    }
    let recorded: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(pages, recorded);
}

#[test]
fn props_placeholder_publishes_without_script() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::copy(
        root().join("apps/hello/app.json"),
        temp.path().join("app.json"),
    )
    .unwrap();
    std::fs::write(
        temp.path().join("app.contract"),
        "component Props\n  view\n    input placeholder=\"Search\"\n",
    )
    .unwrap();
    let html = page(temp.path());
    assert!(html.contains("placeholder=\"Search\""));
    assert!(!html.contains("<script"));
}
