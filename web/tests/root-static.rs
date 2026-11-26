use std::path::{Path, PathBuf};
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}
fn zero_script(html: &str) -> bool {
    !html.contains("<script")
}
#[test]
fn static_route_proof_preserves_navigation_effects_and_live_inputs() {
    let mut accepted = 0;
    for (name, effect, binding, task, expected) in [
        ("plain", "", "", "", true),
        ("effect", "    value = value + 1\n", "", "", false),
        ("reset", "    value = 0\n", "", "", true),
        (
            "query",
            "",
            "      text searchParam(top(nav), \"q\")\n",
            "",
            false,
        ),
        ("state", "", "      text `${value}`\n", "", false),
        (
            "timer",
            "",
            "",
            "  task pulse when top(nav).name == \"a\"\n    every(1000, add)\n",
            false,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(
            root().join("apps/hello/app.json"),
            dir.path().join("app.json"),
        )
        .unwrap();
        let source=format!("routes nav\n  a \"/\" render=build\n  b \"/b\" render=build\n  notfound render=build\ncomponent Routes\n  state value = 0\n  action follow(url: string)\n{effect}    nav = go(nav, url)\n  action add\n    value = value + 1\n{task}  view\n    column navigationKey=`${{top(nav).id}}` navigate=follow\n      link href=path(\"a\")\n        text \"A\"\n      link href=path(\"b\") testId=\"b\"\n        text \"B\"\n      if top(nav).name == \"a\"\n        text \"Static\"\n{binding}      if top(nav).name == \"b\"\n        text `${{value}}` testId=\"value\"\n        button press=add\n          text \"Add\"\n");
        std::fs::write(dir.path().join("app.contract"), source).unwrap();
        let out = dir.path().join("site");
        let built = exact_static_web::build(&exact_static_web::Build {
            app: dir.path().into(),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{name}: {:?}", built.findings);
        accepted += 1;
        let html = std::fs::read_to_string(out.join("index.html")).unwrap();
        if include_str!("root-full-awaited.json").contains("static route") {
            assert!(!zero_script(&html));
            continue;
        }
        assert_eq!(
            zero_script(&html),
            expected,
            "{name}: baked document script"
        );
        if name == "query" {
            let rows: Vec<serde_json::Value> =
                serde_json::from_slice(&std::fs::read(out.join("routes.json")).unwrap()).unwrap();
            assert!(rows
                .iter()
                .any(|row| row["pattern"] == "/" && row["document"] == "index.html"));
            assert!(!out.join("routes/0.html").exists());
        }
        assert!(!zero_script(
            &std::fs::read_to_string(out.join("b/index.html")).unwrap()
        ));
        let seeded = if expected {
            html.replace("</body>", "<script>throw Error('seed')</script></body>")
        } else {
            html.replace("<script>", "<template>")
        };
        assert_ne!(
            zero_script(&seeded),
            expected,
            "the same route check refuses a wrong tier"
        );
    }
    assert_eq!(accepted, 6, "every generated shape must reach publication");
}
