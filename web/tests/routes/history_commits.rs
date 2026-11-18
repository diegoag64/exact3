#[test]
#[ignore = "hourly: publishes the history commit browser matrix"]
fn publish_history_commit_matrix() {
    use std::{fs, path::PathBuf};

    let out = PathBuf::from(std::env::var_os("EXACT_HISTORY_COMMIT_CASES").expect("matrix output"));
    let app = tempfile::tempdir().unwrap();
    let manifest = include_str!("history-app.json");
    fs::write(app.path().join("app.json"), manifest).unwrap();
    let ready = include_str!("history-commits.contract");
    let small = "range(24)";
    assert_eq!(ready.matches(small).count(), 1, "one retained row fixture");
    let many = ready.replace(small, "range(192)");
    let scroller = "scroll width=320 height=150 overflow=\"auto\"";
    assert_eq!(ready.matches(scroller).count(), 1, "one declared scroller");
    let window = ready.replace(scroller, "column width=320 height=150");
    let scalar = include_str!("history-commits-scalar.contract");
    let marker = scalar.replace("plain string", "routeCommit();");
    for (name, source) in [
        ("ready", ready),
        ("many", &many),
        ("window", &window),
        (
            "scalar",
            include_str!("../../../apps/web-fixture/routes/gates/app.contract"),
        ),
        ("split", include_str!("history-commits-split.contract")),
        ("scalar-pop", scalar),
        ("scalar-marker", &marker),
    ] {
        fs::write(app.path().join("app.contract"), source).unwrap();
        for (mode, development) in [("dev", true), ("release", false)] {
            let publication = out.join(mode).join(name);
            let built = exact_static_web::build(&exact_static_web::Build {
                app: app.path().into(),
                out: publication.clone(),
                development,
                fragment: None,
            });
            assert_eq!(built.exit_code, 0, "{name}/{mode}: {:?}", built.findings);
            assert!(
                publication.join("index.html").is_file(),
                "{name}/{mode}: missing entry"
            );
            assert_eq!(
                publication.join("regions").is_dir(),
                name == "split" && !development,
                "{name}/{mode}: unexpected region selection"
            );
            if name == "split" && !development {
                let regions = &built.result["regions"];
                for path in [&regions["continuation"], &regions["templates"]["other"]] {
                    let path = path.as_str().unwrap().strip_prefix('/').unwrap();
                    assert!(publication.join(path).is_file(), "missing region {path}");
                }
                fs::write(
                    out.join("split-regions.json"),
                    serde_json::to_vec(regions).unwrap(),
                )
                .unwrap();
            }
        }
    }
}
