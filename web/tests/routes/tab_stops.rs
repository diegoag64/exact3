use super::generate::root;
use std::{fmt::Write, path::Path};

#[test]
#[ignore = "Build tab keyboard fixtures for the Chrome suite"]
fn tab_stop_publications() {
    let output =
        std::env::var_os("EXACT_TAB_STOPS").expect("Set EXACT_TAB_STOPS to the output directory");
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    std::fs::copy(
        root().join("web/tests/routes/history-app.json"),
        app.join("app.json"),
    )
    .unwrap();
    for (kind, source) in [
        ("routed", ROUTED.into()),
        ("routed-history", include_str!("history.contract").into()),
        ("local-live", LIVE.into()),
        ("local-static", standalone(8)),
        ("local-static-large", standalone(64)),
        ("local-plain", PLAIN.into()),
    ] {
        std::fs::write(app.join("app.contract"), source).unwrap();
        for (mode, development) in [("release", false), ("dev", true)] {
            let result = exact_static_web::build(&exact_static_web::Build {
                app: app.into(),
                out: Path::new(&output).join(kind).join(mode),
                development,
                fragment: None,
            });
            assert_eq!(result.exit_code, 0, "{kind}/{mode}: {:?}", result.findings);
            println!("{kind}/{mode}: {}", result.result["files"]);
        }
    }
}

const ROUTED: &str = r#"routes nav
  tab one "/"
  tab two "/two"
component App
  view
    main
      button testId="before"
        text "Before"
      row role="tablist" aria-label="Views" testId="tabs"
        button href="/" role="tab" aria-selected=(nav.tab == "one") testId="one"
          text "One"
        button href="/two" role="tab" aria-selected=(nav.tab == "two") testId="two"
          text "Two"
      button testId="after"
        text "After"
"#;

const LIVE: &str = r#"component App
  state removed = false
  state lastKey = ""
  action remove
    removed = true
  action toggle(value: bool)
    removed = value
  action keySeen(k: string)
    lastKey = k
  view
    main
      button press=remove testId="before"
        text "Remove first tab"
      row role="tablist" aria-label="Views" testId="tabs"
        column key=keySeen
          button role="tab" aria-selected=true testId="key-tab"
            text "Authored key"
        button role="tab" aria-selected=true display=(removed ? "none" : "block") testId="one"
          text "One"
        button role="tab" testId="two"
          text "Two"
      button testId="after"
        text "After"
      input type="checkbox" checked=removed change=toggle aria-label="Hide first tab"
      text lastKey testId="last-key"
"#;

const PLAIN: &str = r#"component App
  view
    button role="button"
      text "[role=tablist] [role=tab] ArrowRight tabindex"
"#;

fn standalone(count: usize) -> String {
    let mut source = String::from(
        r#"component App
  view
    main
      button testId="before"
        text "Before"
      row role="tablist" aria-label="Views" testId="tabs"
        button role="tab" aria-selected=true testId="one"
          text "One"
        column testId="wrapper"
          button role="tab" testId="two"
            text "Two"
        row role="tablist" aria-label="Nested views" testId="inner"
"#,
    );
    for i in 0..count {
        writeln!(
            source,
            "          button role=\"tab\" testId=\"inner-{i}\"\n            text \"Inner\""
        )
        .unwrap();
    }
    source.push_str(
        r#"      button testId="after"
        text "After"
      dialog testId="dialog"
        button testId="close"
          text "Close"
        row role="tablist" aria-label="Late views"
          button role="tab" aria-selected=true testId="late-one"
            text "Late one"
          button role="tab" testId="late-two"
            text "Late two"
      row role="tablist" aria-label="Hidden selection"
        button role="tab" aria-selected=true display="none" testId="covered-one"
          text "Covered"
        button role="tab" testId="covered-two"
          text "Visible"
      row role="tablist" aria-label="Inert selection"
        button role="tab" aria-selected=true inert=true testId="inert-one"
          text "Inert"
        button role="tab" testId="inert-two"
          text "Reachable"
"#,
    );
    source
}
