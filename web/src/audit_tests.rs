use super::*;
#[test]
fn all_sites_survive_an_earlier_refusal() {
    let mut p = contract::compile(
        r#"component App
  view
    column
      text "First"
      if false
        column aria-controls="absent"
          text "Hidden"
      column navigationBack="back"
        text "Last"
"#,
    )
    .unwrap();
    p.nodes.to_mut()[1].node_type = exact_kernel::NodeType::NativeView as u8;
    let findings = plan(&p, false);
    for needle in ["id reference", "navigationBack"] {
        assert!(
            findings.iter().any(|f| f.class.contains(needle)),
            "missing {needle}: {findings:?}"
        );
    }
}

#[test]
fn later_expression_guards_survive_a_refused_value() {
    let p = contract::compile(
        r#"source rows() as shape number
  url "https://audit.example/rows"
component App
  resource values = rows() as shape number else empty()
  view
    text (performanceNow().toString() + values.toString())
"#,
    )
    .unwrap();
    let findings = plan(&p, false);
    for needle in ["PerformanceNow", "resource text needs a scalar projection"] {
        assert!(
            findings.iter().any(|f| f.class.contains(needle)),
            "missing {needle}: {findings:?}"
        );
    }
}

#[test]
fn seeded_first_guard_collector_loses_the_later_guard() {
    let p = contract::compile(
        r#"source rows() as shape number
  url "https://audit.example/rows"
component App
  resource values = rows() as shape number else empty()
  view
    text (performanceNow().toString() + values.toString())
"#,
    )
    .unwrap();
    let p = crate::plan::Plan::new(&p);
    let code = p
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Prop && b.id == PropId::Text as u16)
        .unwrap()
        .expr;
    let wanted = "resource text needs a scalar projection";
    let current = expr::audit(&p, code, &expr::Scope::default());
    assert!(current.iter().any(|e| e == wanted), "{current:?}");
    let first = expr::lower(&p, code, &expr::Scope::default()).unwrap_err();
    assert!(
        !first.contains(wanted),
        "the first-guard seed must miss the later rule"
    );
    println!("first-guard collector seed refused: {first}; missing {wanted}");
}

#[test]
fn zero_argument_refusal_never_panics() {
    let p =
        contract::compile("component App\n  view\n    text performanceNow().toString()\n").unwrap();
    let p = crate::plan::Plan::new(&p);
    let code = p
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Prop && b.id == PropId::Text as u16)
        .unwrap()
        .expr;
    assert_eq!(
        expr::lower(&p, code, &expr::Scope::default()).unwrap_err(),
        "resource standard function:PerformanceNow"
    );
}

#[test]
fn later_derive_guards_survive_a_refused_value() {
    let p = contract::compile(
        r#"source rows() as shape number
  url "https://audit.example/rows"
component App
  resource values = rows() as shape number else empty()
  derive label = performanceNow().toString() + values.toString()
  view
    text label
"#,
    )
    .unwrap();
    assert!(plan(&p, false)
        .iter()
        .any(|f| f.class == "resource text needs a scalar projection"));
}

#[test]
fn initial_navigation_hint_is_checked_beside_live_projection() {
    let p = contract::compile(
        r#"routes nav
  tab home "/" render=build
  notfound render=build
component App
  view
    column navigationBack="back"
      link href="/"
        text "Home"
"#,
    )
    .unwrap();
    let p = crate::plan::Plan::new(&p);
    assert!(routes::input(&p));
    assert!(plan(&p, false).iter().any(|f| f
        .class
        .contains("navigationBack needs its structural projection")));
}

#[test]
fn refused_statement_keeps_the_compiled_result_shape() {
    let p = contract::compile("component App\n  action run\n    focus(\"target\")\n  view\n    button press=run\n      text \"Run\"\n").unwrap();
    let p = crate::plan::Plan::new(&p);
    let errors = expr::audit(&p, p.actions[0].body, &expr::Scope::default());
    assert_eq!(errors, ["resource Command lowering"]);
}
