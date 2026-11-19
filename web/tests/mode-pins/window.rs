use super::*;

#[test]
fn window_mode_script_bytes() {
    fn accepts(delta: isize, limit: isize) -> bool {
        delta <= limit
    }
    fn script_bytes(html: &str) -> (usize, usize) {
        use std::io::Write;
        let script: String = html
            .split("<script>")
            .skip(1)
            .map(|part| part.split_once("</script>").unwrap().0)
            .collect();
        let mut compressed = Vec::new();
        if !script.is_empty() {
            let mut writer = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
            writer.write_all(script.as_bytes()).unwrap();
        }
        (script.len(), compressed.len())
    }
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    let mut failures = Vec::new();
    for kind in ["static", "controls", "changing-pin"] {
        let controls = if kind != "static" {
            "      input type=\"checkbox\" checked=on input=edit aria-label=\"Checked\"\n"
        } else {
            ""
        };
        for development in [false, true] {
            let mut readings: Vec<(usize, usize)> = Vec::new();
            let mut documents = Vec::new();
            let pin = if kind == "changing-pin" {
                format!("      column {PIN} gap=\"space\"\n")
            } else {
                String::new()
            };
            for dynamic in [false, true] {
                let action = if dynamic { WINDOW_PRESS } else { "" };
                let button = if dynamic {
                    "      button \"Roomy\" press=flip\n"
                } else {
                    "      button \"Roomy\"\n"
                };
                fixture(&app, &format!("component App\n  state on = false\n  action edit(v: bool)\n    on = v\n{action}  view\n    column gap=\"space\"\n{controls}{pin}{button}"));
                let out = temp
                    .path()
                    .join(format!("bytes-{kind}-{development}-{dynamic}"));
                let result = exact_static_web::build(&exact_static_web::Build {
                    app: app.clone(),
                    out: out.clone(),
                    development,
                    fragment: None,
                });
                assert_eq!(result.exit_code, 0, "{:?}", result.findings);
                let files = result.result["files"].as_array().unwrap();
                let entry = files
                    .iter()
                    .find(|row| row["file"] == "index.html")
                    .unwrap();
                documents.push(entry["brotli"].as_i64().unwrap() as isize);
                let html = std::fs::read_to_string(out.join("index.html")).unwrap();
                if kind == "static" && !development && dynamic {
                    use sha2::{Digest, Sha256};
                    let seed = (0..8)
                        .map(|i| format!("{:x}", Sha256::digest([i])))
                        .collect::<String>();
                    let grown = format!("{html}<script>/*{seed}*/</script>");
                    let seeded = script_bytes(&grown).1 as isize - readings[0].1 as isize;
                    assert!(!accepts(seeded, 110), "seeded script fits: {seeded} bytes");
                    println!("seeded literal script refused {seeded} more Brotli bytes");
                }
                readings.push(script_bytes(&html));
            }
            let [literal, dynamic] = readings.as_slice() else {
                unreachable!()
            };
            let delta = dynamic.1 as isize - literal.1 as isize;
            println!("window script fixture={kind} development={development} literal={literal:?} dynamic={dynamic:?} brotli_delta={delta}");
            let limit = if development {
                20
            } else if kind == "static" {
                110
            } else {
                105
            };
            if !accepts(delta, limit) {
                failures.push((kind, development, "script", delta, limit));
            }
            let document_delta = documents[1] - documents[0];
            println!("window document fixture={kind} development={development} brotli={documents:?} delta={document_delta}");
            if (development || kind != "controls") && !accepts(document_delta, limit) {
                failures.push((kind, development, "document", document_delta, limit));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "window-mode script exceeds its Brotli allowance: {failures:?}"
    );
}

const WINDOW_LIFECYCLE: &str = r#"component App
  state shown = false
  action change
    setMode("density", "roomy")
  action mount
    shown = not shown
  view
    column gap="space" testId="reader"
      button "Change" press=change testId="change"
      button "Mount" press=mount testId="mount"
      if shown
        column gap="space" testId="late-branch"
      for item in (shown ? ["Late"] : []) key=item
        column gap="space" testId="late-row"
          text item
"#;

#[test]
#[ignore = "browser publication matrix"]
fn window_lifecycle_publications() {
    let out = std::path::PathBuf::from(std::env::var_os("EXACT_MODE_PINS_OUT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    let view = "  view\n    column gap=\"space\" testId=\"reader\"\n";
    assert_eq!(WINDOW_LIFECYCLE.matches(view).count(), 1);
    let routed = r#"  action next
    nav = push(nav, "/detail")
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" gap="space" testId="reader"
      button "Next" press=next testId="next"
      for tab in nav.tabs key=tab.name
        for entry in tab.stack key=entry.id
          column navigationKey=`${entry.id}`
            if entry.name == "detail"
              column gap="space" testId="late-route"
"#;
    for development in [false, true] {
        fixture(&app, WINDOW_LIFECYCLE);
        build(
            &app,
            &out.join(format!("window-late-{development}")),
            development,
        );
        fixture(
            &app,
            &format!(
                "routes nav\n  tab home \"/\"\n    detail \"/detail\"\n  tab other \"/other\"\n\n{}",
                WINDOW_LIFECYCLE.replacen(view, &routed, 1)
            ),
        );
        build(
            &app,
            &out.join(format!("window-route-{development}")),
            development,
        );
    }
}

const WINDOW_BATCH: &str = r#"component App
  state on = false
  action twice
    setMode("density", "roomy")
    setMode("tone", "strong")
  action both
    setMode("density", "compact")
    on = not on
  action unchanged
    setMode("density", "roomy")
    setMode("density", "compact")
  view
    column gap="space" testId="reader"
      button "Twice" press=twice testId="twice"
      button "Both" press=both testId="both"
      button "Unchanged" press=unchanged testId="unchanged"
      column -exact-mode=(on ? "density=roomy" : "density=compact") gap="space" testId="boundary"
        column -exact-mode="density=compact" gap="space" testId="child"
"#;

#[test]
#[ignore = "browser publication matrix"]
fn window_batch_publications() {
    let out = std::path::PathBuf::from(std::env::var_os("EXACT_MODE_PINS_OUT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fixture(&app, WINDOW_BATCH);
    std::fs::write(
        app.join("app.forma"),
        DESIGN.replace(
            "compact | roomy\n",
            "compact | roomy\n  tone = soft | strong\n",
        ),
    )
    .unwrap();
    for dev in [false, true] {
        build(&app, &out.join(format!("window-batch-{dev}")), dev);
    }
}

const WINDOW_REFUSALS: &str = r#"component App
  state count = 0
  state zero = 0
  state unknown = "unknown"
  state shown = true
  action accept
    setMode("density", "roomy")
  action reset
    setMode("density", "compact")
  action badAxis
    count = count + 1
    setMode("density", "compact")
    setMode(unknown, "compact")
  action badValue
    count = count + 1
    setMode("density", "compact")
    setMode("density", unknown)
  action refuse
    setMode("density", "compact")
    count = count / zero
  action remove
    shown = not shown
  view
    column gap="space" testId="reader"
      button "Accept" press=accept testId="accept"
      button "Reset" press=reset testId="reset"
      button "Bad axis" press=badAxis testId="bad-axis"
      button "Bad value" press=badValue testId="bad-value"
      button "Refuse" press=refuse testId="refuse"
      button "Remove" press=remove testId="remove"
      text `${count}` testId="count"
      if shown
        column -exact-mode="tone=strong" gap="space" testId="removable"
"#;

#[test]
#[ignore = "browser publication matrix"]
fn window_refusal_publications() {
    let out = std::path::PathBuf::from(std::env::var_os("EXACT_MODE_PINS_OUT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fixture(&app, WINDOW_REFUSALS);
    std::fs::write(
        app.join("app.forma"),
        DESIGN.replace(
            "compact | roomy\n",
            "compact | roomy\n  tone = soft | strong\n",
        ),
    )
    .unwrap();
    for dev in [false, true] {
        build(&app, &out.join(format!("window-refusal-{dev}")), dev);
        for id in ["window-a", "window-b"] {
            let result = exact_static_web::build(&exact_static_web::Build {
                app: app.clone(),
                out: out.join(format!("window-fragment-{id}-{dev}")),
                development: dev,
                fragment: Some(id.into()),
            });
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        }
    }
}

#[test]
#[ignore = "browser publication matrix"]
fn window_cold_publications() {
    let out = std::path::PathBuf::from(std::env::var_os("EXACT_MODE_PINS_OUT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    for (initial, axis) in [("compact", "compact | roomy"), ("roomy", "roomy | compact")] {
        for setter in [false, true] {
            let action = if setter { WINDOW_PRESS } else { "" };
            let button = if setter { FLIP } else { "" };
            fixture(
                &app,
                &format!("component App\n{action}  view\n    column gap=\"space\" testId=\"reader\"\n{button}"),
            );
            std::fs::write(
                app.join("app.forma"),
                DESIGN.replace("compact | roomy", axis),
            )
            .unwrap();
            let mut engine = Interim::new(&app.join("app.contract"), 1).unwrap();
            engine.open("/").unwrap();
            let Answered::Node(Some(reader)) = engine
                .sync(Question::Find {
                    test_id: "reader".into(),
                })
                .unwrap()
            else {
                panic!("missing cold reader")
            };
            let gap = if initial == "compact" { "4px" } else { "8px" };
            assert_eq!(engine.style_trace(reader, "row_gap").unwrap()[0].value, gap);
            for dev in [false, true] {
                let html = build(
                    &app,
                    &out.join(format!("window-cold-{initial}-{setter}-{dev}")),
                    dev,
                );
                if !setter && !dev {
                    assert!(!html.contains("<script"));
                }
                if setter {
                    assert!(html.contains(&format!("<body data-exact-mode=\"density={initial}\">")));
                }
            }
        }
    }
}

#[test]
fn window_mode_names_tokens_with_incompatible_shapes() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fixture(
        &app,
        &format!("component App\n{WINDOW_PRESS}  view\n    column box-shadow=\"shade\"\n{FLIP}"),
    );
    for dev in [false, true] {
        let design = "forma shapes\n\naxes\n  density = compact | roomy\n\ntheme\n  shade: box-shadow = 0 1px 3px #000000\n    when density=roomy: 0 1px 4px #111111";
        std::fs::write(app.join("app.forma"), format!("{design}\n")).unwrap();
        build(&app, &temp.path().join(format!("same-shape-{dev}")), dev);

        std::fs::write(
            app.join("app.forma"),
            format!("{design}, 0 2px 4px #222222\n"),
        )
        .unwrap();
        let output = temp.path().join(format!("different-shape-{dev}"));
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.clone(),
            out: output.clone(),
            development: dev,
            fragment: None,
        });
        assert_ne!(result.exit_code, 0);
        assert!(!output.exists());
        assert!(
            result.findings.iter().any(|finding| {
                finding.message.contains(
                    "style box_shadow reads token \"shade\" with different declaration shapes",
                )
            }),
            "{:?}",
            result.findings
        );
    }
}
