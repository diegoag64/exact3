use exact_static_web::{build, Build};
#[test]
fn navigation_back_is_an_inert_browser_history_hint() {
    let app =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/back-hint");
    let temp = tempfile::tempdir().unwrap();
    let result = build(&Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    assert!(html.contains("Browser history"));
    let plain = temp.path().join("plain");
    std::fs::create_dir(&plain).unwrap();
    std::fs::write(
        plain.join("app.json"),
        include_str!("../../apps/web-fixture/back-hint/app.json"),
    )
    .unwrap();
    std::fs::write(
        plain.join("app.contract"),
        include_str!("../../apps/web-fixture/back-hint/app.contract")
            .replace(" navigationBack=\"back\"", ""),
    )
    .unwrap();
    let baseline = build(&Build {
        app: plain,
        out: temp.path().join("baseline"),
        development: false,
        fragment: None,
    });
    assert_eq!(baseline.exit_code, 0, "{:?}", baseline.findings);
    assert_eq!(
        html,
        std::fs::read_to_string(temp.path().join("baseline/index.html")).unwrap()
    );
    println!("navigationBack helper bytes: raw=0 Brotli=0; entire document identical");
    let inert = |page: &str| {
        !page.contains("<script") && !page.contains("navigationBack") && !page.contains("<button")
    };
    assert!(inert(&html));
    let seeded = html.replace("</main>", "<button>Back</button></main>");
    assert_ne!(seeded, html);
    assert!(
        !inert(&seeded),
        "a projected back control must fail the same admission check"
    );
}
