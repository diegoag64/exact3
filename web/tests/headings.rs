#[allow(dead_code)]
mod support;

fn built(level: u32) -> (tempfile::TempDir, exact_op::Envelope) {
    let temp = tempfile::tempdir().unwrap();
    std::fs::copy(
        support::hello().join("app.json"),
        temp.path().join("app.json"),
    )
    .unwrap();
    std::fs::write(
        temp.path().join("app.contract"),
        format!(
            "component Title\n  view\n    text \"Title\" role=\"heading\" aria-level={level}\n"
        ),
    )
    .unwrap();
    let result = exact_static_web::build(&support::options(temp.path(), &temp.path().join("site")));
    (temp, result)
}
fn heading(html: &str, level: u32) -> Result<(), &'static str> {
    if (html.contains(&format!("<h{level}>")) || html.contains(&format!("<h{level} ")))
        && html.contains(&format!(">Title</h{level}>"))
        && !html.contains("<script")
    {
        Ok(())
    } else {
        Err("the heading element or its script-free content differs")
    }
}
#[test]
fn headings_emit_their_platform_elements_without_script() {
    for level in 1..=6 {
        let (temp, result) = built(level);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
        heading(&html, level).unwrap();
    }
}
#[test]
fn seeded_wrong_element_and_out_of_range_level_are_refused() {
    let (temp, result) = built(2);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    heading(&html, 2).unwrap();
    assert!(heading(&html.replace("h2", "div"), 2).is_err());
    let (temp, result) = built(7);
    assert_ne!(result.exit_code, 0);
    assert!(result
        .findings
        .iter()
        .any(|f| f.message.contains("Heading level must be 1 to 6")));
    assert!(!temp.path().join("site").exists());
}

#[test]
fn layout_rules_are_emitted_only_for_uncovered_properties() {
    let app = tempfile::tempdir().unwrap();
    std::fs::copy(
        support::hello().join("app.json"),
        app.path().join("app.json"),
    )
    .unwrap();
    for development in [false, true] {
        for (heading, button, expected) in [
            ("margin=0", "box-sizing=\"border-box\"", [false, false]),
            ("margin-top=7", "box-sizing=\"border-box\"", [true, false]),
            ("margin=0", "", [false, true]),
        ] {
            let entry = app.path().join("app.contract");
            std::fs::write(&entry, format!(
                "component App\n  view\n    column\n      text \"Title\" role=\"heading\" aria-level=2 {heading}\n      button appearance=\"none\" {button}\n        text \"Action\"\n      text \"data-exact-layout=h data-exact-layout=b\"\n"
            )).unwrap();
            let output = tempfile::tempdir().unwrap();
            let mut options = support::options(app.path(), &output.path().join("site"));
            options.development = development;
            let result = exact_static_web::build(&options);
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
            let html = std::fs::read_to_string(options.out.join("index.html")).unwrap();
            let sheet = html
                .split_once("<style>")
                .unwrap()
                .1
                .split_once("</style>")
                .unwrap()
                .0;
            let rules = [
                sheet.contains("{margin-block:0}"),
                sheet.contains("{box-sizing:content-box}"),
            ];
            assert_eq!(rules, expected);
            assert!(html.contains(">data-exact-layout=h data-exact-layout=b<"));
        }
    }
}
