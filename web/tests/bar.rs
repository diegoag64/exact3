use std::path::{Path, PathBuf};

#[test]
fn bar_publication() {
    let temporary = tempfile::tempdir().unwrap();
    let out = std::env::var_os("EXACT_BAR_SITE")
        .map(PathBuf::from)
        .unwrap_or_else(|| temporary.path().join("site"));
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture");
    let built = exact_static_web::build(&exact_static_web::Build {
        app,
        out: out.clone(),
        development: std::env::var_os("EXACT_BAR_DEVELOPMENT").is_some(),
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    assert!(out.join("routes.json").is_file());
    std::fs::write(
        out.join("reading.json"),
        serde_json::to_vec_pretty(&built.result).unwrap(),
    )
    .unwrap();
}
