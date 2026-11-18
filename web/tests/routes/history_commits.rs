#[test]
#[ignore = "hourly: publishes the history commit browser matrix"]
fn publish_history_commit_matrix() {
    use std::{fs, path::PathBuf};

    let out = PathBuf::from(std::env::var_os("EXACT_HISTORY_COMMIT_CASES").expect("matrix output"));
    let temporary = tempfile::tempdir().unwrap();
    let app = temporary.path().join("app");
    fs::create_dir(&app).unwrap();
    let manifest = include_str!("history-app.json");
    fs::write(app.join("app.json"), manifest).unwrap();
    let ready = include_str!("history-commits.contract");
    let small = "range(24)";
    assert_eq!(ready.matches(small).count(), 1, "one retained row fixture");
    let many = ready.replace(small, "range(192)");
    let scroller = "scroll width=320 height=150 overflow=\"auto\"";
    assert_eq!(ready.matches(scroller).count(), 1, "one declared scroller");
    let window = ready.replace(scroller, "column width=320 height=150");
    let window_many = window.replace(small, "range(192)");
    let split = include_str!("history-commits-split.contract");
    let extent = "text \"Other content\" height=";
    assert_eq!(split.matches(extent).count(), 1, "one cold extent");
    let cold = split.replace(extent, "text \"Other content\" width=1800 height=");
    let cold = format!(
        "{cold}        scroll width=320 height=100 overflow=\"auto\"\n          text \"Element content\" height=200\n"
    );
    let scalar = include_str!("history-commits-scalar.contract");
    let marker = scalar.replace("plain string", "routeCommit();");
    for (name, source) in [
        ("ready", ready),
        ("many", &many),
        ("split", split),
        ("split-scroll", &cold),
        ("window", &window),
        ("window-many", &window_many),
        ("plain", "component Plain\n  view\n    text \"Hello\"\n"),
        (
            "scalar",
            include_str!("../../../apps/web-fixture/routes/gates/app.contract"),
        ),
        ("scalar-pop", scalar),
        ("scalar-marker", &marker),
    ] {
        fs::write(app.join("app.contract"), source).unwrap();
        for (mode, development) in [("dev", true), ("release", false)] {
            let publication = out.join(mode).join(name);
            let built = exact_static_web::build(&exact_static_web::Build {
                app: app.clone(),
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
                name.starts_with("split") && !development,
                "{name}/{mode}: unexpected region selection"
            );
            if name.starts_with("split") && !development {
                let regions = &built.result["regions"];
                for path in [&regions["continuation"], &regions["templates"]["other"]] {
                    let path = path.as_str().unwrap().strip_prefix('/').unwrap();
                    assert!(publication.join(path).is_file(), "missing region {path}");
                }
                fs::write(
                    publication.join("matrix-regions.json"),
                    serde_json::to_vec(regions).unwrap(),
                )
                .unwrap();
            }
        }
    }
    let restore = include_str!("history-restore.contract");
    let mut accepted = 0;
    for (mode, development) in [("dev", true), ("release", false)] {
        for split in [false, true] {
            if split && development {
                continue;
            }
            for size in [24, 192] {
                for panes in [0, 1, 2] {
                    let source = restore.replace("range(24)", &format!("range({size})"));
                    let start = "        if panes\n";
                    let end = "        if rows\n          for";
                    let (head, rest) = source.split_once(start).unwrap();
                    let (pane, tail) = rest.split_once(end).unwrap();
                    let mut source = head.to_owned();
                    if panes > 0 {
                        source.push_str(start);
                        source.push_str(pane);
                        if panes == 2 {
                            source.push_str(
                                &pane.replace("testId=\"scroll\"", "testId=\"scroll-2\""),
                            );
                        }
                    }
                    source.push_str(end);
                    source.push_str(tail);
                    if !split {
                        source = source.replace(" render=request", " render=build");
                    }
                    fs::write(app.join("app.contract"), source).unwrap();
                    let publication = out
                        .join(mode)
                        .join(format!("restore-{}-{panes}-{size}", u8::from(split)));
                    let built = exact_static_web::build(&exact_static_web::Build {
                        app: app.clone(),
                        out: publication.clone(),
                        development,
                        fragment: None,
                    });
                    assert_eq!(built.exit_code, 0, "{publication:?}: {:?}", built.findings);
                    assert_eq!(
                        publication.join("regions").is_dir(),
                        split,
                        "{publication:?}"
                    );
                    if split {
                        fs::write(
                            publication.join("matrix-regions.json"),
                            serde_json::to_vec(&built.result["regions"]).unwrap(),
                        )
                        .unwrap();
                    }
                    accepted += 1;
                }
            }
        }
    }
    assert_eq!(accepted, 18);
    let restore = restore.replace(" render=request", " render=build");
    let pane = restore
        .split_once("        if panes\n")
        .unwrap()
        .1
        .split_once("        if rows\n          for")
        .unwrap()
        .0
        .replace(
            "height=2400 min-height=2400",
            "height=2400 min-height=2400 width=1200",
        );
    let recovery = restore
        .replace("  state panes = true", "  state panes = true\n  state first = true")
        .replace(
            "  action follow",
            "  action toggleFirst\n    first = !first\n  action follow",
        )
        .replace(
            "      if top(nav).name == \"home\"",
            "      button press=toggleFirst testId=\"first\"\n        text \"First pane\"\n      link href=\"#anchor\" testId=\"fragment\"\n        text \"Fragment\"\n      text \"Anchor\" id=\"anchor\"\n      text \"if(!published||traversing||publishing)return;const focus= /*restore-scroll*/\" testId=\"scroll-marker\"\n      if top(nav).name == \"home\"",
        )
        .replace(
            "        if panes\n",
            &format!(
                "        if panes\n{}        if first\n",
                pane.replace("testId=\"scroll\"", "testId=\"scroll-2\"")
            ),
        )
        .replace("height=2400 min-height=2400 testId=", "height=2400 min-height=2400 width=1200 testId=");
    fs::write(app.join("app.contract"), recovery).unwrap();
    for (mode, development) in [("dev", true), ("release", false)] {
        let publication = out.join(mode).join("scroll-recovery");
        let built = exact_static_web::build(&exact_static_web::Build {
            app: app.clone(),
            out: publication.clone(),
            development,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{publication:?}: {:?}", built.findings);
        assert!(publication.join("index.html").is_file());
    }
}
