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

const FLIP: &str = "      button \"Flip\" press=flip testId=\"flip\"\n";
const PIN: &str = "-exact-mode=(on ? \"density=roomy\" : \"density=compact\")";

#[test]
#[ignore = "browser publication matrix"]
fn changing_mode_count_fixtures_publish() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    let output = std::env::var_os("EXACT_MODE_PINS_OUT")
        .map_or_else(|| temp.path().join("sites"), std::path::PathBuf::from);
    let mut refusals = Vec::new();
    for placement in ["alone", "nested", "keyed", "scroller", "routed"] {
        for size in [8, 512] {
            for development in [false, true] {
                let mut source = String::from("component App\n  state on = false\n  state quiet = false\n  action flip\n    on = not on\n  action idle\n    quiet = not quiet\n  view\n    column\n");
                source.push_str(FLIP);
                source.push_str("      button \"Idle\" press=idle testId=\"idle\"\n");
                let mut prefix = "      ".to_owned();
                if placement == "nested" {
                    source.push_str(&format!("{prefix}column {PIN} testId=\"outer\"\n"));
                    prefix.push_str("  ");
                }
                if placement == "keyed" {
                    source.push_str(&format!("{prefix}for item in [\"item\"] key=item\n"));
                    prefix.push_str("  ");
                }
                if placement == "routed" {
                    source.insert_str(
                        0,
                        "routes nav\n  tab home \"/\"\n  tab other \"/other\"\n\n",
                    );

                    let view = "  view\n";
                    assert_eq!(source.matches(view).count(), 1);
                    source = source.replacen(view, "  action home\n    nav = select(nav, \"home\")\n  action other\n    nav = select(nav, \"other\")\n  view\n", 1);
                    let root = "  view\n    column\n";
                    assert_eq!(source.matches(root).count(), 1);
                    source = source.replacen(
                        root,
                        "  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"back\"\n",
                        1,
                    );
                    source.push_str("      button \"Home\" press=home testId=\"show-home\"\n      button \"Other\" press=other testId=\"show-other\"\n      for tab in nav.tabs key=tab.name\n        for entry in tab.stack key=entry.id\n          column navigationKey=`${entry.id}`\n            if entry.name == \"home\"\n");
                    prefix = "              ".into();
                }
                let pin = if placement == "nested" {
                    "-exact-mode=(on ? \"tone=strong\" : \"tone=soft\")"
                } else {
                    PIN
                };
                source.push_str(&format!(
                    "{prefix}column {pin} gap=\"space\" testId=\"boundary\"\n"
                ));
                prefix.push_str("  ");
                if placement == "scroller" {
                    source.push_str(&format!("{prefix}scroll height=100 overflow=\"auto\"\n"));
                    prefix.push_str("  ");
                }
                let containers = 1 + usize::from(placement == "scroller");
                for index in 0..size - containers {
                    source.push_str(&format!(
                        "{prefix}text \"{index}\" testId=\"retained-{index}\"\n"
                    ));
                }
                if placement == "routed" {
                    source.push_str(
                        "            else\n              text \"Covered\" testId=\"other\"\n",
                    );
                }
                fixture(&app, &source);
                std::fs::write(
                    app.join("app.forma"),
                    DESIGN.replace(
                        "compact | roomy\n",
                        "compact | roomy\n  tone = soft | strong\n",
                    ),
                )
                .unwrap();
                let result = exact_static_web::build(&exact_static_web::Build {
                    app: app.clone(),
                    out: output.join(format!("{placement}-{size}-{development}")),
                    development,
                    fragment: None,
                });
                if result.exit_code != 0 {
                    refusals.push(format!(
                        "{placement}/{size}/{development}: {:?}",
                        result
                            .findings
                            .iter()
                            .map(|finding| &finding.message)
                            .collect::<Vec<_>>()
                    ));
                }
            }
        }
    }
    assert!(refusals.is_empty(), "{}", refusals.join("\n"));
}

fn resolved_ink(engine: &mut Interim, target: &str) -> Option<String> {
    let Answered::Node(node) = engine
        .sync(Question::Find {
            test_id: target.into(),
        })
        .unwrap()
    else {
        panic!("invalid Find reply");
    };
    let node = node?;
    Some(
        engine
            .read_development(|runner, _, _| {
                let node = runner.kernel().node(node).unwrap();
                let row = exact_kernel::StyleId::TextColor;
                let exact_kernel::RowValue::ColorValue(color) = node.computed(row) else {
                    panic!("expected themed colour");
                };
                let color = color.resolve(node.color_scheme_dark().unwrap_or(false));
                let mut rendered = String::new();
                exact_runner::agent::row_json(
                    row,
                    exact_kernel::RowValue::ColorValue(exact_kernel::ColorValue::Fixed(color)),
                    &mut rendered,
                );
                Ok(serde_json::from_str::<String>(&rendered).unwrap())
            })
            .unwrap(),
    )
}

#[test]
#[ignore = "browser publication matrix"]
fn scheme_boundary_publications() {
    use exact_engine_api::{Event, Verdict};
    let out = std::path::PathBuf::from(
        std::env::var_os("EXACT_MODE_PINS_OUT").expect("browser publication directory"),
    );
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("scheme");
    let design = "forma scheme\n\ntheme\n  ink = light-dark(#111111, #eeeeee)\n";
    fixture(&app, "component App\n  view\n    column color-scheme=\"light\" color=\"ink\"\n      column color-scheme=\"dark\"\n        text \"Inherited\" testId=\"inherited\"\n      column color-scheme=\"dark\" color=\"ink\"\n        text \"Redeclared\" testId=\"redeclared\"\n");
    std::fs::write(app.join("app.forma"), design).unwrap();
    let mut engine = Interim::new(&app.join("app.contract"), 1).unwrap();
    engine.open("/").unwrap();
    for target in ["inherited", "redeclared"] {
        assert_eq!(
            resolved_ink(&mut engine, target).as_deref(),
            Some("#eeeeee")
        );
    }
    for development in [false, true] {
        build(
            &app,
            &out.join(format!("scheme-{development}")),
            development,
        );
    }

    let source = "component App\n  state dark = false\n  action flip\n    dark = not dark\n  view\n    column color-scheme=\"light\" color=\"ink\"\n      button \"Flip\" press=flip testId=\"flip\"\n      input type=\"checkbox\" checked=dark aria-label=\"Dark\"\n      column color-scheme=(dark ? \"dark\" : \"light\") testId=\"boundary\"\n        text \"Inherited\" testId=\"inherited\"\n        if dark\n          text \"Mounted later\" testId=\"late\"\n        column color=\"#123456\"\n          column color-scheme=\"dark\"\n            text \"Fixed\" testId=\"fixed\"\n";
    fixture(&app, source);
    std::fs::write(app.join("app.forma"), design).unwrap();
    let mut engine = Interim::new(&app.join("app.contract"), 1).unwrap();
    engine.open("/").unwrap();
    let mut expected = Vec::new();
    for step in 0..3 {
        if step > 0 {
            let Answered::Node(Some(node)) = engine
                .sync(Question::Find {
                    test_id: "flip".into(),
                })
                .unwrap()
            else {
                panic!("missing flip");
            };
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        expected.push(["inherited", "late", "fixed"].map(|id| resolved_ink(&mut engine, id)));
    }
    std::fs::write(
        out.join("live-scheme.json"),
        serde_json::to_vec(&expected).unwrap(),
    )
    .unwrap();
    for development in [false, true] {
        build(
            &app,
            &out.join(format!("live-scheme-{development}")),
            development,
        );
    }
}

fn readings(app: &Path, ids: &[&str]) -> serde_json::Value {
    use exact_engine_api::{Event, Verdict};
    let mut engine = Interim::new(&app.join("app.contract"), 1).unwrap();
    engine.open("/").unwrap();
    let steps: Vec<_> = (0..3)
        .map(|step| {
            if step > 0 {
                let Answered::Node(Some(node)) = engine
                    .sync(Question::Find {
                        test_id: "flip".into(),
                    })
                    .unwrap()
                else {
                    panic!("missing flip");
                };
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
            ids.iter()
                .map(|&id| {
                    let Answered::Node(node) =
                        engine.sync(Question::Find { test_id: id.into() }).unwrap()
                    else {
                        panic!("invalid Find reply");
                    };
                    let style = node.map(|node| {
                        let trace = &engine.style_trace(node, "row_gap").unwrap()[0];
                        serde_json::json!({"value":trace.value,"selection":trace.selection})
                    });
                    (id, style)
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        })
        .collect();
    serde_json::json!(steps)
}

#[test]
#[ignore = "browser publication matrix"]
fn changing_modes_publish_engine_readings() {
    let out = std::path::PathBuf::from(
        std::env::var_os("EXACT_MODE_PINS_OUT").expect("browser publication directory"),
    );
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    let originals = Path::new(env!("CARGO_MANIFEST_DIR")).join("../session/tests/style_origins");
    let original = std::fs::read_to_string(originals.join("selection.contract")).unwrap();
    let design = std::fs::read_to_string(originals.join("selection.forma")).unwrap();
    assert_eq!(original.matches(PIN).count(), 1);
    fixture(
        &app,
        &original.replacen(PIN, "-exact-mode=\"density=compact\"", 1),
    );
    std::fs::write(app.join("app.forma"), &design).unwrap();
    let compact = exact_static_web::build(&exact_static_web::Build {
        app: app.clone(),
        out: out.join("compact-refusal"),
        development: false,
        fragment: None,
    });
    assert_ne!(compact.exit_code, 0);
    assert!(
        compact.findings.iter().any(|finding| finding
            .message
            .contains("non-scalar or persisted active state")),
        "{:?}",
        compact.findings
    );
    for on in [false, true] {
        let declaration = "state on = false";
        assert_eq!(original.matches(declaration).count(), 1);
        let source = original.replacen(declaration, &format!("state on = {on}"), 1);
        fixture(&app, &source);
        std::fs::write(app.join("app.forma"), &design).unwrap();
        let expected = readings(&app, &["mode"]);
        std::fs::write(out.join(format!("full-{on}.json")), expected.to_string()).unwrap();
        for development in [false, true] {
            build(
                &app,
                &out.join(format!("full-{on}-{development}")),
                development,
            );
        }
    }

    let source = format!("component App\n  state on = false\n  action flip\n    on = not on\n  view\n    column\n{FLIP}      column {PIN} gap=\"space\" testId=\"boundary\"\n        column\n          column\n            column gap=\"held\" testId=\"deep\"\n        column -exact-mode=\"density=compact\" gap=\"space\" testId=\"nearer\"\n        column -exact-mode=\"tone=strong\" gap=\"mix\" testId=\"inner\"\n          column gap=\"mix\" testId=\"below\"\n        for item in [\"one\", \"two\"] key=item\n          column -exact-mode=(item == \"one\" ? \"tone=strong\" : \"tone=soft\") gap=\"mix\" testId=item\n        if on\n          column -exact-mode=\"tone=strong\" gap=\"mix\" testId=\"late\"\n      text \"const stamp=JSON.stringify(prepared);\" testId=\"authored\"\n");
    let design = design.replace("  density = compact | roomy\n", "  density = compact | roomy\n  tone = soft | strong\n  board = matte | gloss\n")
        + "  mix = small\n    when density=roomy tone=strong: 12px\n  held = small\n    when density=roomy: large\n    when board=gloss density=roomy: 16px\n";
    let ids = [
        "boundary", "deep", "nearer", "inner", "below", "one", "two", "late",
    ];
    for on in [false, true] {
        assert_eq!(source.matches("state on = false").count(), 1);
        fixture(
            &app,
            &source.replacen("state on = false", &format!("state on = {on}"), 1),
        );
        std::fs::write(app.join("app.forma"), &design).unwrap();
        let expected = readings(&app, &ids);
        std::fs::write(out.join(format!("nested-{on}.json")), expected.to_string()).unwrap();
        for development in [false, true] {
            build(
                &app,
                &out.join(format!("nested-{on}-{development}")),
                development,
            );
        }
    }

    let source = format!("component App\n  state on = false\n  state amount = 1\n  state zero = 0\n  action flip\n    on = not on\n  action refuse\n    on = not on\n    amount = amount / zero\n  view\n    column\n{FLIP}      button \"Refuse\" press=refuse testId=\"refuse\"\n      text `${{amount}}` testId=\"amount\"\n      column {PIN} gap=\"space\" testId=\"boundary\"\n        text \"Leaf\"\n");
    fixture(&app, &source);
    for development in [false, true] {
        build(
            &app,
            &out.join(format!("refused-{development}")),
            development,
        );
    }

    let source = format!("component App\n  state on = false\n  state quiet = false\n  action flip\n    on = not on\n  action edit(v: bool)\n    quiet = v\n  view\n    column\n{FLIP}      input type=\"checkbox\" checked=quiet input=edit aria-label=\"Quiet\"\n      column {PIN} gap=\"space\" testId=\"boundary\"\n        text \"Leaf\"\n");
    assert_eq!(source.matches(PIN).count(), 1);
    for development in [false, true] {
        for dynamic in [false, true] {
            let source = if dynamic {
                source.clone()
            } else {
                source.replacen(PIN, "-exact-mode=\"density=compact\"", 1)
            };
            fixture(&app, &source);
            build(
                &app,
                &out.join(format!("bytes-{dynamic}-{development}")),
                development,
            );
        }
    }
}

#[test]
fn changing_modes_refuse_incompatible_binding_shapes_by_name() {
    let cases = [
        ("text_color", "ink", "\n      text \"ink\" color=\"ink\"", "dials\n  accent: color = inherit\n\ntheme\n  ink = accent\n    when density=roomy: #123456\n"),
        ("tint_color", "ink", "\n      image \"symbol:add\" -exact-tint-color=\"ink\"", "theme\n  ink = currentcolor\n    when density=roomy: #123456\n"),
        ("height", "size", " height=\"size\"", "theme\n  size: length = 8px\n    when density=roomy: 100%\n"),
        ("box_shadow", "shade", " box-shadow=\"shade\"", "theme\n  shade: box-shadow = 0 1px 3px #000000\n    when density=roomy: 0 1px 3px #000000, 0 2px 4px #111111\n"),
        ("box_shadow", "shade", " box-shadow=\"shade\"", "theme\n  shade: box-shadow = 0 1px 3px #000000\n    when density=roomy: 0 1px 3px light-dark(#000000, #eeeeee)\n"),
    ];
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    let mut failures = vec![];
    for (index, (property, token, binding, design)) in cases.iter().enumerate() {
        let source = format!("component App\n  state on = false\n  action flip\n    on = not on\n  view\n    column {PIN}{binding}\n{FLIP}");
        fixture(&app, &source);
        std::fs::write(
            app.join("app.forma"),
            format!("forma shapes\n\naxes\n  density = compact | roomy\n\n{design}"),
        )
        .unwrap();
        for development in [false, true] {
            let output = temp.path().join(format!("shape-{index}-{development}"));
            let result = exact_static_web::build(&exact_static_web::Build {
                app: app.clone(),
                out: output.clone(),
                development,
                fragment: None,
            });
            let messages: Vec<_> = result
                .findings
                .iter()
                .map(|finding| finding.message.as_str())
                .collect();
            let identifies = messages.iter().any(|message| match index {
                0 => {
                    message.contains(token)
                        && message.contains("mixes inherited and authored values")
                }
                1 => message.contains("currentcolor") && message.contains("no token can hold"),
                2 => message.contains("100%") && message.contains("not a percentage"),
                _ => message.contains(property) && message.contains(token),
            });
            if result.exit_code == 0 || !identifies || output.join("index.html").exists() {
                failures.push(format!(
                    "{index}/{development}: exit={} messages={messages:?}",
                    result.exit_code
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "browser publication matrix"]
fn pressable_boundary_publications() {
    let out = std::path::PathBuf::from(
        std::env::var_os("EXACT_MODE_PINS_OUT").expect("browser publication directory"),
    );
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("scheme");
    let source = r##"component App
  state dark = false
  action flip
    dark = not dark
  view
    column color-scheme="light"
      button "Flip" press=flip testId="flip"
      input type="checkbox" checked=dark aria-label="Dark"
      column color="#123456"
        button "Literal" appearance="none" color-scheme="dark" testId="literal"
        button "Disabled" appearance="none" color-scheme="dark" disabled=true testId="disabled"
        link href="#target" color-scheme="dark" testId="link"
          text "Link"
        select value="one" aria-label="Choice" color-scheme="dark" testId="select"
          option "One" value="one"
        input value="Sample" aria-label="Sample" color-scheme="dark" testId="field"
      button "Unset" appearance="none" color-scheme="dark" testId="unset"
      column color="ink"
        button "Themed" appearance="none" color-scheme="dark" testId="themed"
      text "Target" id="target"
"##;
    fixture(&app, source);
    std::fs::write(
        app.join("app.forma"),
        "forma scheme

theme
  ink = light-dark(#111111, #eeeeee)
",
    )
    .unwrap();
    let mut engine = Interim::new(&app.join("app.contract"), 1).unwrap();
    engine.open("/").unwrap();
    let ids = [
        "literal", "unset", "themed", "disabled", "link", "select", "field",
    ];
    let rows = ids.map(|id| (id, resolved_ink(&mut engine, id)));
    drop(engine);
    assert_eq!(rows[0].1.as_deref(), Some("#123456"));
    assert_eq!(rows[2].1.as_deref(), Some("#eeeeee"));
    std::fs::write(
        out.join("pressable.json"),
        serde_json::to_vec(&rows).unwrap(),
    )
    .unwrap();
    for development in [false, true] {
        build(
            &app,
            &out.join(format!("pressable-{development}")),
            development,
        );
    }
}
