use super::{admit, compile};

#[test]
fn display_empty_guards_require_closed_keywords() {
    let source = r#"component App:
  state query = " "
  action edit(value: string):
    query = value
  view:
    view display=(query.trim().isEmpty() ? "flex" : "none")
"#;
    for seed in [
        source.replace(r#""none""#, r#""grid""#),
        source.replace(r#""none""#, "query"),
        source.replace(r#""none""#, "query.trim()"),
        source.replace("isEmpty()", r#"toLowerCase() == "x""#),
    ] {
        let gaps = admit(&compile(&seed)).unwrap().missing;
        assert_eq!(
            gaps.get("style-binding.computed"),
            Some(&1),
            "{seed}: {gaps:?}"
        );
    }
    for guard in [
        r#"query.trim() == """#,
        "query.isEmpty()",
        "query.trim().isEmpty()",
        r#"query.trim().endsWith("x")"#,
    ] {
        let plan = compile(&source.replace("query.trim().isEmpty()", guard));
        assert_eq!(admit(&plan).unwrap().missing, Default::default(), "{guard}");
        assert_eq!(
            exact_core_plan::guard_calls(&plan),
            exact_core_plan::GUARD_CALLS
        );
    }
}

#[test]
fn display_first_requires_closed_keywords_and_a_supported_call() {
    let source = include_str!("../fixtures/display-first.contract");
    for seed in [
        source.replace(r#""none""#, r#""grid""#),
        source.replace(r#""none""#, r#"(first(items) ?? "none")"#),
        source.replace("first(items)", "items.at(0)"),
    ] {
        let gaps = admit(&compile(&seed)).unwrap().missing;
        assert_eq!(
            gaps.get("style-binding.computed"),
            Some(&2),
            "{seed}: {gaps:?}"
        );
    }
    let plan = compile(source);
    assert_eq!(admit(&plan).unwrap().missing, Default::default());
    assert_eq!(
        exact_core_plan::guard_calls(&plan),
        exact_core_plan::GUARD_CALLS
    );
}

fn reject_display(plan: &exact_plan::Plan) {
    for flags in [0, exact_core_plan::CONTROLS] {
        let mut links = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web);
        links.property_mask |= flags;
        let gaps = links.admit(plan).unwrap().missing;
        assert_eq!(
            gaps.get("style-binding.computed"),
            Some(&1),
            "{flags}: {gaps:?}"
        );
    }
}

#[test]
fn display_length_guard_requires_closed_supported_alternatives() {
    let page = |fallback: &str| {
        compile(&format!(
            r#"component App:
  state query = "a"
  state mode = "none"
  action setMode(value: string):
    mode = value
  view:
    view display=(query.length > 0 ? "flex" : {fallback})
"#
        ))
    };
    let plan = page("\"none\"");
    assert_eq!(admit(&plan).unwrap().missing, Default::default());
    assert_eq!(
        exact_core_plan::guard_calls(&plan),
        exact_core_plan::GUARD_CALLS
    );
    let mut host = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web);
    host.property_mask |= exact_core_plan::CONTROLS;
    assert!(host.admit(&plan).unwrap().missing.is_empty());
    host.property_mask &= !exact_core_plan::GUARD_CALLS;
    let mut sites = Vec::new();
    let gaps = host
        .admit_with_binding_sites(&plan, |id, key| {
            if key == "style-binding.computed" {
                sites.push(plan.binding(id));
            }
        })
        .unwrap()
        .missing;
    assert_eq!(gaps.get("style-binding.computed"), Some(&1), "{gaps:?}");
    assert_eq!(sites.len(), 1);
    assert_eq!(sites[0].kind, exact_plan::BindingKind::Style);
    assert_eq!(sites[0].id, exact_kernel_style::StyleId::Display as u16);
    assert!(sites[0].written);
    for alternative in ["mode", "\"grid\""] {
        reject_display(&page(alternative));
    }
}

#[test]
fn masking_display_guards_preserves_open_text_colours() {
    const LINKS: exact_core_plan::Links = exact_core_plan::Links {
        property_mask: exact_core_link::DYNAMIC.property_mask & !exact_core_plan::GUARD_CALLS,
        ..exact_core_link::DYNAMIC
    };
    let plan = compile(
        r##"component App:
  state query = "a"
  view:
    text "Result" color=(query.includes("a") ? "#111111" : "#222222")
"##,
    );
    let links = LINKS.in_column(exact_core_plan::StyleColumn::Web);
    let selected = links
        .admit_linked::<true, { LINKS.selection() }>(&plan)
        .unwrap();
    assert!(selected.missing.is_empty(), "{:?}", selected.missing);
    assert_eq!(links.admit(&plan).unwrap().missing, selected.missing);
}

#[test]
fn display_length_guard_needs_one_writer_even_with_host_controls() {
    super::grid_columns::check_one_writer(
        r#"component App:
  state query = "shown"
  view:
    view display="flex":
      view display=(query.length > 0 ? "flex" : "none")
"#,
        exact_kernel_style::StyleId::Display,
    );
}

#[test]
fn display_length_guard_checks_inactive_keywords_against_the_theme() {
    use exact_core_plan::StyleColumn;
    for (query, inactive) in [("", "flex"), ("shown", "none")] {
        let plan = compile(&format!(
            r#"component App:
  state query = "{query}"
  view:
    view display="block":
      for name, i in [query] key=i:
        view height=24 display=(name.length > 0 ? "flex" : "none")
"#
        ));
        let themed = |name| {
            let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan.clone());
            builder.theme_entry(name, "", "#123456");
            builder.finish().unwrap()
        };
        let unrelated = themed("accent");
        assert!(admit(&unrelated).unwrap().missing.is_empty());
        exact_core_link::emit(&unrelated).unwrap();
        let conflict = themed(inactive);
        reject_display(&conflict);
        let development = exact_core_link::development(&conflict, StyleColumn::Web, false);
        let missing = development.admit(&conflict).unwrap().missing;
        assert_eq!(missing.get("style-binding.computed"), Some(&1));
        assert!(exact_core_link::emit(&conflict).is_err());
    }
}

#[test]
fn display_length_guard_refuses_length_tokens_before_the_keyword_is_parsed() {
    use exact_core_plan::StyleColumn;
    for (query, word) in [("", "flex"), ("shown", "none")] {
        let plan = compile(&format!(
            r#"component App:
  state query = "{query}"
  view:
    view display=(query.length > 0 ? "flex" : "none")
"#
        ));
        let themed = |kind, value| {
            let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan.clone());
            builder.theme_token(word, "", value, kind, &[]);
            builder.finish().unwrap()
        };
        let number = themed(2, "12");
        assert!(admit(&number).unwrap().missing.is_empty());
        exact_core_link::emit(&number).unwrap();
        let length = themed(1, "12px");
        reject_display(&length);
        assert!(exact_core_link::emit(&length).is_err());
        for plan in [
            length,
            themed(1, if word == "flex" { "none" } else { "flex" }),
        ] {
            let links = exact_core_link::development(&plan, StyleColumn::Web, false);
            let missing = links.admit(&plan).unwrap().missing;
            assert_eq!(
                missing.get("style-binding.computed"),
                Some(&1),
                "{word}: {missing:?}"
            );
        }
    }
}

#[test]
fn display_theme_collisions_follow_the_retained_interval() {
    for before in ["", "      if shown:\n        view display=\"block\"\n"] {
        let plan = compile(&format!(
            r#"component App:
  state shown = true
  view:
    view display="block":
{before}      view display="block":
        view display=(shown ? "flex" : "none")
      if shown:
        view display="block"
"#
        ));
        let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
        builder.theme_entry("flex", "", "#123456");
        let plan = builder.finish().unwrap();
        if before.is_empty() {
            let missing = admit(&plan).unwrap().missing;
            assert!(missing.is_empty(), "{missing:?}");
            exact_core_link::emit(&plan).unwrap();
        } else {
            reject_display(&plan);
            assert!(exact_core_link::emit(&plan).is_err());
        }
    }
}

#[test]
fn display_length_guard_keeps_its_choice_when_the_design_changes() {
    use exact_core::layout_seam::Constraints;
    use exact_core_plan::{PlanRef, StyleColumn};

    let column = StyleColumn::Web;
    for (source, token) in [
        (include_str!("../fixtures/display-length.contract"), "flex"),
        (
            include_str!("../fixtures/display-length-row.contract"),
            "accent",
        ),
    ] {
        let plan = compile(source);
        let design = |colour| {
            let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan.clone());
            builder.theme_entry(token, "", colour);
            builder.finish().unwrap()
        };
        let space = Constraints::new(320 * 64, 640 * 64);
        let mut session = super::boot(&design("#123456"), 1, space, column).unwrap();
        let root = session.reader().node_at(0).unwrap().id;
        let panel = session.reader().child_order(root).get(0).unwrap();
        for (colour, height) in [("#abcdef", 0), ("#123456", 24 * 64)] {
            session.action(exact_plan::ActionsId(0), &[]).unwrap();
            let next = PlanRef::new(design(colour));
            session
                .replace_design_plan(next, exact_core_link::dynamic(column), &[root])
                .unwrap();
            let scene = session.reader();
            assert_eq!(scene.child_order(root).get(0), Some(panel));
            assert_eq!(
                scene.get(panel).unwrap().layout.unwrap().rect.height,
                height
            );
            if token == "flex" {
                let label = scene.child_order(panel).get(0).unwrap();
                assert_eq!(scene.get(label).unwrap().text, "#123456");
            }
        }
    }
}

#[test]
fn display_length_guard_needs_styles_even_with_host_controls() {
    use exact_core_plan::{Links, CONTROLS, GUARD_CALLS};

    const HOST: Links = Links {
        styles: None,
        property_mask: (exact_core_link::DYNAMIC.property_mask | CONTROLS) & !GUARD_CALLS,
        ..exact_core_link::DYNAMIC
    };
    let source = r#"component App:
  state query = "a"
  view:
    view display=(query.length > 0 ? "flex" : "grid")
"#;
    let gaps = |source: &str| {
        HOST.in_column(exact_core_plan::StyleColumn::Web)
            .admit_linked::<true, { HOST.selection() }>(&compile(source))
            .unwrap()
            .missing
    };
    let plain = source.replace(r#"(query.length > 0 ? "flex" : "grid")"#, r#""flex""#);
    assert!(gaps(&plain).is_empty());
    let grid = r#"component App:
  state wide = false
  view:
    view display="grid" grid-template-columns=(wide ? "1fr 1fr" : "1fr")
"#;
    assert!(admit(&compile(grid)).unwrap().missing.is_empty());
    for candidate in [source, &source.replace("grid", "none"), grid] {
        let missing = gaps(candidate);
        assert_eq!(
            missing.get("style-binding.computed"),
            Some(&1),
            "{missing:?}"
        );
    }
}

#[test]
fn display_length_guard_cannot_prove_a_callers_display_keyword() {
    use exact_kernel_style::{PropId, StyleId};
    use exact_plan::{BindingKind, Plan};
    let mut plan = compile(
        r#"component App:
  view:
    column:
      Panel(query="", mode="grid")
      Panel(query="shown", mode="none")
component Panel(query: string, mode: string):
  view:
    view display=(query.length > 0 ? "flex" : "none"):
      text (query.length > 0 ? "flex" : mode)
      text mode
      text "none"
"#,
    );
    assert!(admit(&plan).unwrap().missing.is_empty());
    let display = plan
        .bindings
        .iter()
        .position(|b| {
            b.kind == BindingKind::Style
                && b.id == StyleId::Display as u16
                && exact_core_plan::literal_value(&plan, &b).is_none()
        })
        .unwrap();
    let mode = plan
        .derives
        .iter()
        .position(|d| plan.str(d.name).ends_with("::mode"))
        .unwrap();
    assert!(plan.derives[mode].unsettled);
    let text: Vec<_> = plan
        .bindings
        .iter()
        .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::Text as u16)
        .collect();
    let [choice, prop, none] = text.as_slice() else {
        panic!("expected three text expressions")
    };
    let closed = plan.bindings.get(display).unwrap().expr;
    // A caller can supply grid even when the body of the prop only returns supported keywords.
    plan.derives[mode].body = none.expr;
    let wire = Plan::decode(&plan.encode()).unwrap();
    assert!(!exact_core_plan::closed_words(&wire, prop, |_| {}));
    for (expr, body) in [(prop.expr, closed), (choice.expr, none.expr)] {
        plan.derives[mode].body = body;
        plan.bindings.to_mut()[display].expr = expr;
        let wire = Plan::decode(&plan.encode()).unwrap();
        reject_display(&wire);
    }
}
