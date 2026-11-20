use std::path::{Path, PathBuf};

#[test]
fn journey_publications() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let out = std::env::var_os("EXACT_JOURNEY_OUTPUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| temp.path().into());
    for (mode, development) in [("release", false), ("development", true)] {
        let dest = out.join(mode);
        let result = exact_static_web::build(&exact_static_web::Build {
            app: root.join("apps/web-fixture/turn-journey"),
            out: dest.clone(),
            development,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{mode}: {:?}", result.findings);
        let html = std::fs::read_to_string(dest.join("index.html")).unwrap();
        assert_eq!(html.contains("r.turnWork=$work;"), development);
    }
}
