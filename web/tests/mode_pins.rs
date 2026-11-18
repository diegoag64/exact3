use exact_engine_api::{Answered, Engine, Question};
use exact_engine_interim::Interim;
use exact_style::StyleRead;
use std::path::Path;

const SOURCE: &str = r#"component App
  view
    column -exact-mode="density=roomy"
      column
        column gap="space" testId="reader"
      column -exact-mode="density=compact" gap="space" testId="nearer"
"#;
const DESIGN: &str = r#"forma pins

axes
  density = compact | roomy

theme
  space = 4px
    when density=roomy: 8px
"#;

fn fixture(app: &Path, source: &str) {
    std::fs::create_dir_all(app).unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    std::fs::write(app.join("app.forma"), DESIGN).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Static mode pins","app":{"name":"Static mode pins","id":"dev.exact.staticpins"}}"#,
    )
    .unwrap();
}

fn build(app: &Path, out: &Path, development: bool) -> String {
    let result = exact_static_web::build(&exact_static_web::Build {
        app: app.into(),
        out: out.into(),
        development,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    std::fs::read_to_string(out.join("index.html")).unwrap()
}

fn paints(html: &str, target: &str, expected: &str) -> Result<(), String> {
    let marker = format!("data-testid=\"{target}\"");
    let declaration = format!("row-gap:{expected};");
    let (_, tag) = html
        .split_once(&marker)
        .ok_or_else(|| format!("missing {target}"))?;
    let tag = tag.split('>').next().unwrap();
    if !tag.contains(&declaration) {
        return Err(format!("{target} needs {declaration} in {tag}"));
    }
    Ok(())
}

#[test]
fn static_mode_pins_fold_to_the_engines_css_without_release_script() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fixture(&app, SOURCE);
    let mut engine = Interim::new(&app.join("app.contract"), 1).unwrap();
    engine.open("/").unwrap();
    for (target, expected) in [("reader", "8px"), ("nearer", "4px")] {
        let Answered::Node(Some(node)) = engine
            .sync(Question::Find {
                test_id: target.into(),
            })
            .unwrap()
        else {
            panic!("missing engine node {target}");
        };
        assert_eq!(
            engine.style_trace(node, "row_gap").unwrap()[0].value,
            expected
        );
    }
    for dev in [false, true] {
        let html = build(&app, &temp.path().join(format!("site-{dev}")), dev);
        paints(&html, "reader", "8px").unwrap();
        paints(&html, "nearer", "4px").unwrap();
        assert!(!html.contains("var(--exact-token"));
        if !dev {
            assert!(!html.contains("<script"));
        }
        if let Some(output) = std::env::var_os("EXACT_STATIC_PINS_OUT") {
            std::fs::write(Path::new(&output).join(format!("static-{dev}.html")), html).unwrap();
        }
    }
}

#[test]
fn seeded_static_mode_pin_ignored_by_the_emitter_fails_its_css_check() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    let pin = " -exact-mode=\"density=roomy\"";
    assert_eq!(SOURCE.matches(pin).count(), 1);
    fixture(&app, &SOURCE.replacen(pin, "", 1));
    for dev in [false, true] {
        let html = build(&app, &temp.path().join(format!("seed-{dev}")), dev);
        paints(&html, "reader", "4px").unwrap();
        let error = paints(&html, "reader", "8px").unwrap_err();
        assert!(error.starts_with("reader needs row-gap:8px;"), "{error}");
    }
}
