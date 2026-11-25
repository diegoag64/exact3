use contract_lower::{style_names::STYLE_NAMES, tags::AttrTarget};
use exact_kernel::{style::Rect, Dimension, Env, RowValue, StyleId, StyleProps, StyleValue};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

const FORMS: &[(&str, &str)] = &[
    ("gutter", "max(0px, calc((100% - 480px) / 2))"),
    (
        "safe",
        "calc(env(-exact-safe-area-corners-inset-top) + 8px)",
    ),
    ("local", "calc(var(--exact-safe-area-inset-left) + 8px)"),
    (
        "readable",
        "max(calc(env(-exact-safe-area-corners-inset-left) + 16px), env(-exact-readable-content-corners-inset-left))",
    ),
    (
        "margins",
        "max(0px, calc(env(-exact-readable-content-corners-inset-left) - env(-exact-layout-margins-corners-inset-left)))",
    ),
    ("segment", "env(viewport-segment-left 1 0)"),
    (
        "fallback",
        "calc(env(viewport-segment-left 1 0, env(-exact-layout-margins-inset-left)) + 5px)",
    ),
    ("percent", "25%"),
    (
        "nested",
        "clamp(3px, min(calc((10vw + 18px) / 2), 100px), 200px)",
    ),
    ("signed", "calc(8px - 2vw)"),
    ("absolute", "1in"),
    ("bad-unit", "calc(1qu + 2px)"),
    ("bad-text", "not a length"),
    ("bad-env", "calc(env(-exact-unknown-inset-left) + 5px)"),
];
const BASIS: f32 = 600.;
const MANIFEST: &str = r#"{"name":"Dimension comparison","app":{"id":"dev.exact.dimensions","name":"Dimension comparison"}}"#;

fn publish(source: &str, development: bool) -> (tempfile::TempDir, exact_op::Envelope) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("app.json"), MANIFEST).unwrap();
    fs::write(dir.path().join("app.contract"), source).unwrap();
    let envelope = build(dir.path(), &dir.path().join("site"), development);
    (dir, envelope)
}

fn build(app: &Path, out: &Path, development: bool) -> exact_op::Envelope {
    exact_static_web::build(&exact_static_web::Build {
        app: app.into(),
        out: out.into(),
        development,
        fragment: None,
    })
}

fn html(dir: &Path) -> String {
    fs::read_to_string(dir.join("site/index.html")).unwrap()
}

fn env() -> Env {
    Env {
        viewport_width: 1000.,
        viewport_height: 800.,
        ..Default::default()
    }
    .with_insets(11., 13., 17., 19.)
    .with_segments(
        2,
        1,
        vec![
            Rect {
                x: 0.,
                y: 0.,
                width: 480.,
                height: 800.,
            },
            Rect {
                x: 520.,
                y: 0.,
                width: 480.,
                height: 800.,
            },
        ],
    )
}

fn expected(row: StyleId, value: &str, env: &Env) -> Result<f32, String> {
    let mut style = StyleProps::default();
    style
        .set_dynamic(row, &StyleValue::Text(value.into()))
        .map_err(|err| format!("{err:?}"))?;
    let RowValue::Dimension(value) = style.get(row) else {
        panic!("{} changed codec", row.name())
    };
    assert!(!matches!(value, Dimension::Auto));
    let resolved = value.at_basis(env, BASIS);
    let admits_negative = style.set_dynamic(row, &StyleValue::Number(-1.)).is_ok();
    Ok(if admits_negative {
        resolved
    } else {
        resolved.max(0.)
    })
}

fn excluded(field: &str) -> Option<&'static str> {
    if field.starts_with("hit_slop_") {
        Some("host hit testing has no CSS property")
    } else if field.starts_with("local_inset_") {
        Some("local inset overrides need an inherited content-owner projection")
    } else if field == "baseline_shift" {
        Some("inline atoms need the paragraph atom projection")
    } else {
        None
    }
}

fn property(row: StyleId) -> &'static str {
    STYLE_NAMES
        .iter()
        .find_map(|(name, origin, target)| match target {
            AttrTarget::Styles([id]) if *id == row && origin.starts_with("css ") => Some(*name),
            _ => None,
        })
        .unwrap_or_else(|| panic!("dimension {} has no CSS probe", row.name()))
}

fn node(row: StyleId, declaration: &str, id: &str) -> String {
    use StyleId::*;
    if matches!(row, Cx | Cy | R | X | Y | Rx | Ry) {
        let tag = if matches!(row, Cx | Cy | R) {
            "circle"
        } else {
            "rect"
        };
        format!("      svg width=600 height=600\n        {tag} testId=\"{id}\" {declaration}\n")
    } else {
        format!("      box testId=\"{id}\" {declaration}\n")
    }
}

fn fixture_start() -> String {
    "component Dimensions\n  view\n    column width=600 height=600 testId=\"holder\"\n".into()
}

fn dimension_rows() -> Vec<StyleId> {
    let schema: Value =
        serde_json::from_str(include_str!("../../kernel/tables/schema.json")).unwrap();
    schema["styles"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["codec"] == "dimension")
        .map(|row| StyleId::from_bit(row["bit"].as_u64().unwrap() as u32).unwrap())
        .collect()
}

#[test]
fn dimensions_from_the_schema() {
    exact_kernel::style::link_segments();
    let rows = dimension_rows();
    let environment = env();
    let mut failures = Vec::new();
    let mut browser = BTreeMap::<String, Vec<Value>>::new();
    for (mode, development) in [("release", false), ("development", true)] {
        let (mut accepted, mut refused, mut omitted) = (0, 0, 0);
        for &(form, value) in FORMS {
            let mut source = fixture_start();
            let mut probes = Vec::new();
            for &row in &rows {
                if let Some(reason) = excluded(row.name()) {
                    if development && form == FORMS[0].0 {
                        println!("DIMENSION_OMITTED {}: {reason}", row.name());
                    }
                    omitted += 1;
                    continue;
                }
                let css = property(row);
                let id = format!("{}-{form}", row.name());
                let declaration = format!("{css}={}", json!(value));
                match expected(row, value, &environment) {
                    Ok(pixels) => {
                        source.push_str(&node(row, &declaration, &id));
                        probes.push(json!({"id": id, "css": css, "pixels": pixels}));
                    }
                    Err(reason) => {
                        let mut invalid = fixture_start();
                        invalid.push_str(&node(row, &declaration, &id));
                        let (dir, result) = publish(&invalid, development);
                        if dir.path().join("site").exists()
                            || result.exit_code != 1
                            || !result.findings.iter().any(|d| {
                                d.message.contains(css)
                                    && !d.fixes.is_empty()
                                    && (form != "bad-env"
                                        || d.message.contains("-exact-unknown-inset-left"))
                            })
                        {
                            failures.push(format!(
                                "{mode} {id}: expected {reason}, got {:?}",
                                result.findings
                            ));
                        } else {
                            refused += 1;
                        }
                    }
                }
            }
            if probes.is_empty() {
                continue;
            }
            let (dir, result) = publish(&source, development);
            if result.exit_code == 0 {
                accepted += probes.len();
                browser
                    .entry(mode.into())
                    .or_default()
                    .push(json!({"form": form, "html": html(dir.path()), "probes": probes}));
            } else {
                failures.push(format!(
                    "{mode} {form}: {}",
                    serde_json::to_string(&result.findings).unwrap()
                ));
            }
        }
        println!(
            "DIMENSION_MATRIX {mode} rows={} accepted={accepted} refused={refused} omitted={omitted}",
            rows.len()
        );
        if accepted < 375 || refused < 115 {
            failures.push(format!(
                "{mode}: need at least 375 accepted and 115 refused cases"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    if let Some(path) = std::env::var_os("EXACT_DIMENSION_MATRIX") {
        fs::write(path, serde_json::to_vec(&browser).unwrap()).unwrap();
    }
}

fn live_fixture(count: usize, selected: bool, shell: &str) -> String {
    let rows = (0..count)
        .map(|id| format!("DimensionRow(id={id})"))
        .collect::<Vec<_>>()
        .join(", ");
    let routes = match shell {
        "one-route" => "routes nav\n  home \"/\" render=build\n",
        "two-routes" => "routes nav\n  home \"/\" render=build\n  other \"/other\" render=build\n",
        _ => "",
    };
    let scroll = if shell == "scroller" {
        r#"height=120 overflow-y="auto""#
    } else {
        "height=600"
    };
    format!(
        r#"{routes}shape DimensionRow
  id: number
component Dimensions
  state selected = {selected}
  state stretched = false
  state turns = 0
  derive selectedLength = selected ? "max(0px, calc((100% - 480px) / 2))" : "calc(env(-exact-safe-area-corners-inset-left) + 8px)"
  derive interpolated = `min(100px, ${{selectedLength}})`
  derive kept = turns >= 0 ? "calc(env(-exact-layout-margins-inset-left) + 10px)" : "10px"
  derive span = stretched ? "240px" : "200px"
  action toggle
    selected = not selected
  action stretch
    stretched = not stretched
  action quiet
    turns = turns + 1
  action refuse(divisor: number)
    selected = not selected
    turns = turns / divisor
  view
    column width=600 {scroll} testId="holder"
      button press=toggle testId="toggle"
        text "Toggle"
      button press=stretch testId="stretch"
        text "Stretch"
      button press=quiet testId="quiet"
        text "Quiet"
      button press=refuse(0) testId="refuse"
        text "Refuse"
      text `${{turns}}` testId="turns"
      text "authored env( and calc(" testId="marker"
      for row in [{rows}] key=row.id
        column testId=`row-${{row.id}}` padding-left=(row.id == 0 ? interpolated : kept) width=(row.id == 0 ? span : "200px") height=20 flex-shrink=0
"#
    )
}

const BOUND_VALUES: [&str; 2] = [
    "min(100px, env(viewport-segment-left 1 0))",
    "min(100px, calc(env(-exact-readable-content-inset-left) + 13px))",
];

fn bound_schema_fixture(selected: bool) -> (String, [Vec<Value>; 2]) {
    let mut source = format!(
        r#"component Dimensions
  state selected = {selected}
  derive length = selected ? "calc(env(-exact-readable-content-inset-left) + 13px)" : "env(viewport-segment-left 1 0)"
  derive interpolated = `min(100px, ${{length}})`
  action toggle
    selected = not selected
  view
    column width=600 height=600 testId="holder"
      button press=toggle testId="toggle"
        text "Toggle"
"#
    );
    let mut probes = [Vec::new(), Vec::new()];
    let environment = env();
    for row in dimension_rows()
        .into_iter()
        .filter(|row| excluded(row.name()).is_none())
    {
        let css = property(row);
        let id = row.name();
        source.push_str(&node(row, &format!("{css}=interpolated"), id));
        for (probes, value) in probes.iter_mut().zip(BOUND_VALUES) {
            let pixels = expected(row, value, &environment).unwrap();
            probes.push(json!({"id": id, "css": css, "pixels": pixels}));
        }
    }
    (source, probes)
}

fn hidden_fixture(open: bool, wide: bool) -> String {
    format!(
        r#"component Dimensions
  state open = {open}
  state wide = {wide}
  derive length = wide ? "calc(var(--exact-safe-area-inset-left) + 51px)" : "30px"
  action reveal
    open = not open
  action resize
    wide = not wide
  view
    column testId="holder"
      button press=reveal testId="reveal"
        text "Reveal"
      button press=resize testId="resize"
        text "Resize"
      if open
        box width=length height=20 testId="hidden-length"
"#
    )
}

fn shared_condition_fixture(count: usize, selected: bool) -> String {
    let repeated = "${piece}".repeat(count);
    format!(
        r#"component Dimensions
  state selected = {selected}
  derive prefix = selected ? "calc(10px" : "20"
  derive piece = not selected ? "" : " + 1px"
  derive suffix = selected ? ")" : "px"
  derive length = `${{prefix}}{repeated}${{suffix}}`
  action toggle
    selected = not selected
  view
    column testId="holder"
      button press=toggle testId="toggle"
        text "Toggle"
      box width=length height=20 testId="shared-length"
"#
    )
}

const PERCENT_FALLBACK: &str = r#"component Dimensions
  view
    column height="env(viewport-segment-height 1 0, 50%)" testId="holder"
"#;

#[test]
fn authored_markers_with_plain_lengths_select_no_dimension_carrier() {
    let source = include_str!("dimensions/plain-lengths.contract");
    for development in [false, true] {
        let (dir, result) = publish(source, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let document = html(dir.path());
        assert!(document.contains("authored env( and calc("));
        assert!(document.contains("padding-left:8px"));
        assert!(!document.contains("--exact-safe-area-inset-"));
        if !development {
            assert!(!document.contains("<script"));
        }
    }
}

#[test]
fn a_provably_dead_arm_does_not_select_bound_length_code() {
    let source = r#"component Dimensions
  state count = 0
  derive length = count == 0 ? "137px" : "139px"
  action increment
    count = count + 1
  view
    column testId="holder"
      button press=increment
        text `${count}`
      if false
        box width=length
"#;
    for development in [false, true] {
        let (dir, result) = publish(source, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        assert!(
            !html(dir.path()).contains("137px"),
            "dead arm selected length code"
        );
    }
}

fn pointer_fixture() -> String {
    let mut source = r#"shape Window
  pointer: string
component Dimensions
  resource viewport = exactViewport() as shape Window
  view
    column testId="holder"
"#
    .to_owned();
    for (id, fallback) in [
        ("comment", "8px /* <probe> */"),
        ("string", r#""<probe>""#),
        ("tokens", "<probe>"),
    ] {
        let value = format!("env(safe-area-inset-left, {fallback})");
        source.push_str(&format!(
            "      box testId=\"{id}\" width=(viewport.pointer == \"coarse\" ? {} : \"30px\") height=20\n",
            json!(value)
        ));
    }
    source.push_str(r#"      box testId="attribute" width="env(safe-area-inset-left, \"<probe>\")"
      box testId="pointer-inset" width=(viewport.pointer == "coarse" ? "calc(var(--exact-safe-area-inset-left) + 8px)" : "30px")
"#);
    source
}

#[test]
fn review_dimensions_publish_with_their_css_context_and_reachable_values() {
    let mut pages = BTreeMap::new();
    let mut failures = Vec::new();
    for (mode, development) in [("release", false), ("development", true)] {
        let mut cases = vec![
            ("pointer".into(), pointer_fixture()),
            ("percent".into(), PERCENT_FALLBACK.into()),
            (
                "local".into(),
                format!(
                    "{}      box padding-left=\"calc(var(--exact-safe-area-inset-left) + 8px)\"\n",
                    fixture_start()
                ),
            ),
        ];
        for selected in [false, true] {
            cases.push((
                format!("hidden-{selected}"),
                hidden_fixture(selected, false),
            ));
            for count in [1, 8] {
                cases.push((
                    format!("shared-{count}-{selected}"),
                    shared_condition_fixture(count, selected),
                ));
            }
        }
        cases.push(("hidden-wide".into(), hidden_fixture(true, true)));
        for (case, source) in cases {
            let (dir, result) = publish(&source, development);
            let name = format!("{mode}-{case}");
            if result.exit_code != 0 {
                failures.extend(
                    result
                        .findings
                        .iter()
                        .map(|d| format!("{name}: {}", d.message)),
                );
                continue;
            }
            let document = html(dir.path());
            if case == "pointer" {
                if !document.contains("data-exact-pointer") {
                    failures.push(format!("{name}: missing pointer dimension stylesheet"));
                }
                if document.contains("<probe>") {
                    failures.push(format!("{name}: raw opening angle bracket in pointer CSS"));
                }
            }
            if case == "percent" && !document.contains("html{height:100%;height:100dvh}") {
                failures.push(format!(
                    "{name}: fallback percentage has no definite root height"
                ));
            }
            if case == "local" {
                for edge in ["top", "right", "bottom", "left"] {
                    if !document.contains(&format!(
                        "--exact-safe-area-inset-{edge}:env(safe-area-inset-{edge})"
                    )) {
                        failures.push(format!("{name}: document has no local inset for {edge}"));
                    }
                }
            }
            pages.insert(name, document);
        }
    }
    if let Some(path) = std::env::var_os("EXACT_DIMENSION_REVIEWS") {
        fs::write(path, serde_json::to_vec(&pages).unwrap()).unwrap();
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn bound_dimensions_publish_before_and_after_the_derive_changes() {
    exact_kernel::style::link_segments();
    let mut failures = Vec::new();
    let mut pages = BTreeMap::new();
    for (mode, development) in [("release", false), ("development", true)] {
        for selected in [false, true] {
            let (source, probes) = bound_schema_fixture(selected);
            let (dir, result) = publish(&source, development);
            let name = format!("{mode}-schema-{selected}");
            if result.exit_code == 0 {
                pages.insert(
                    name,
                    json!({"html": html(dir.path()), "probes": probes[usize::from(selected)]}),
                );
            } else {
                failures.push(format!("{name}: {:?}", result.findings));
            }
        }
        for shell in ["standalone", "scroller", "one-route", "two-routes"] {
            for n in [8, 64] {
                for selected in [false, true] {
                    let name = format!("{mode}-{shell}-{n}-{selected}");
                    let (dir, result) = publish(&live_fixture(n, selected, shell), development);
                    if result.exit_code == 0 {
                        pages.insert(name, json!(html(dir.path())));
                    } else {
                        failures.push(format!("{name}: {:?}", result.findings));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    if let Some(path) = std::env::var_os("EXACT_DIMENSION_BINDINGS") {
        fs::write(path, serde_json::to_vec(&pages).unwrap()).unwrap();
    }
}

#[test]
fn unknown_inset_in_a_bound_alternative_names_the_variable() {
    let source = r#"component Dimensions
  state selected = true
  derive length = selected ? "10px" : "calc(env(-exact-unknown-inset-left) + 5px)"
  action toggle
    selected = not selected
  view
    column padding-left=length
      button press=toggle
        text "Toggle"
"#;
    for development in [false, true] {
        let (dir, result) = publish(source, development);
        assert_eq!(result.exit_code, 1);
        assert!(!dir.path().join("site").exists());
        assert!(
            result.findings.iter().any(|d| {
                d.message.contains("-exact-unknown-inset-left")
                    && d.message.contains("safe-area-inset-")
                    && !d.fixes.is_empty()
            }),
            "{:?}",
            result.findings
        );
    }
}

#[test]
fn unknown_inset_in_a_comparison_names_the_variable() {
    for value in [
        "max(env(-exact-unknown-inset-left), 8px)",
        "max(var(--exact-unknown-inset-left), 8px)",
    ] {
        let source = format!(
            r#"component Dimensions
  state selected = false
  derive length = selected ? {} : "10px"
  action toggle
    selected = not selected
  view
    column padding-left=length
      button press=toggle
        text "Toggle"
"#,
            json!(value)
        );
        for development in [false, true] {
            let (dir, result) = publish(&source, development);
            assert_eq!(result.exit_code, 1);
            assert!(!dir.path().join("site").exists());
            assert!(
                result.findings.iter().any(|d| {
                    d.message.contains("-exact-unknown-inset-left") && !d.fixes.is_empty()
                }),
                "{value}: {:?}",
                result.findings
            );
        }
    }
}

#[test]
fn a_local_inset_override_is_refused_by_its_custom_property_name() {
    let source = fixture_start()
        + r#"      box --exact-safe-area-inset-left="41px" padding-left="calc(var(--exact-safe-area-inset-left) + 8px)"
"#;
    for development in [false, true] {
        let (dir, result) = publish(&source, development);
        assert_eq!(result.exit_code, 1);
        assert!(!dir.path().join("site").exists());
        assert!(
            result.findings.iter().any(|d| {
                d.message.contains("--exact-safe-area-inset-left") && !d.fixes.is_empty()
            }),
            "{:?}",
            result.findings
        );
    }
}
