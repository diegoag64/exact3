use contract_lower::layout_trial::literal;
use exact_kernel::{AxisOffer, Offer, StyleId};
use exact_plan::BindingKind;
use layout_protocol::{apply, boot, Arm};

fn frames(mut k: exact_kernel::Kernel) -> Vec<(u32, exact_kernel::Frame)> {
    let roots: Vec<_> = k.roots().to_vec();
    for root in roots {
        k.compute_layout(
            root,
            Offer {
                width: AxisOffer::Definite(390.),
                height: AxisOffer::Definite(844.),
            },
        )
        .unwrap();
    }
    k.arena()
        .iter_live()
        .map(|s| (k.arena().local_id(s), k.arena().frame(s)))
        .collect()
}

#[test]
fn c_is_exactly_the_existing_lowering() {
    let source = "component A\n  view\n    column\n      row\n        view width=100 padding=12\n        text \"Longestword\"\n";
    let p = contract::compile(source).unwrap();
    let bytes = p.encode();
    let c = apply(p.clone(), Arm::C).unwrap();
    assert_eq!(c.encode(), bytes);
    let wrong = apply(p.clone(), Arm::D).unwrap();
    assert_ne!(
        wrong.encode(),
        bytes,
        "the same byte comparison refuses a D-as-C seed"
    );
    let expected = frames(boot(p, "/", 390.).unwrap());
    assert_eq!(expected, frames(boot(c, "/", 390.).unwrap()));
    assert_ne!(
        expected,
        frames(boot(wrong, "/", 390.).unwrap()),
        "the same frame comparison refuses a D-as-C seed"
    );
}

#[test]
fn d_resets_items_but_retains_text_replaced_and_authored_rows() {
    let src = "component A\n  view\n    column\n      row\n        view width=100 padding=12\n        view min-width=25 box-sizing=\"content-box\"\n        text \"Longestword\"\n        image \"x.png\"\n";
    let p = apply(contract::compile(src).unwrap(), Arm::D).unwrap();
    let rows = |i: usize| {
        p.nodes
            .get(i)
            .unwrap()
            .bindings
            .iter()
            .map(|id| p.bindings.get(id.0 as usize).unwrap())
            .collect::<Vec<_>>()
    };
    let value = |i, style| {
        rows(i)
            .into_iter()
            .find(|r| r.kind == BindingKind::Style && r.id == style as u16)
            .and_then(|r| literal(&p, r.expr))
    };
    assert_eq!(
        value(2, StyleId::MinWidth),
        Some(exact_plan::Value::Number(0.))
    );
    assert_eq!(
        value(3, StyleId::MinWidth),
        Some(exact_plan::Value::Number(25.))
    );
    assert_eq!(
        value(3, StyleId::BoxSizing).unwrap().as_str(),
        Some("content-box")
    );
    for i in [4, 5] {
        assert_eq!(value(i, StyleId::MinWidth), None);
    }
    assert_eq!(value(0, StyleId::MinWidth), None);
}

#[test]
fn aliases_are_equal_in_both_arms_and_zstack_is_one_cell() {
    let src = "component A\n  view\n    vstack\n      hstack\n        spacer\n        text \"A\"\n      zstack\n        view width=20 height=30\n        view width=40 height=10\n";
    for arm in [Arm::C, Arm::D] {
        let k = boot(
            apply(contract::compile(src).unwrap(), arm).unwrap(),
            "/",
            390.,
        )
        .unwrap();
        let f = frames(k);
        assert_eq!(f[5].1.x, f[6].1.x);
        assert_eq!(f[5].1.y, f[6].1.y);
    }
}

#[test]
fn the_web_build_reads_its_own_manifest_selection_and_refuses_an_unknown_set() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/layout-protocol-output/manifest-selection-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("app.contract"),
        "component A\n  view\n    column\n      view width=100 padding=12\n",
    )
    .unwrap();
    for arm in ["C", "D"] {
        std::fs::write(
            root.join("app.json"),
            format!(r#"{{"name":"Example","app":{{"id":"dev.exact.layout","name":"Example"}},"layoutDefaults":"{arm}"}}"#),
        )
        .unwrap();
        let plan = contract::compile_path(&root.join("app.contract")).unwrap();
        let rows = plan
            .nodes
            .get(1)
            .unwrap()
            .bindings
            .iter()
            .map(|i| plan.bindings.get(i.0 as usize).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            rows.iter()
                .any(|r| r.kind == BindingKind::Style && r.id == StyleId::MinHeight as u16),
            arm == "D"
        );
        let options = exact_static_web::Build {
            app: root.clone(),
            out: root.join(format!("out-{arm}")),
            development: false,
            fragment: None,
        };
        let result = exact_static_web::build(&options);
        assert_eq!(result.exit_code, 0, "{result:?}");
        let html = std::fs::read_to_string(options.out.join("index.html")).unwrap();
        assert_eq!(html.contains("min-height:0"), arm == "D", "{html}");
    }
    std::fs::write(
        root.join("app.json"),
        r#"{"name":"Example","app":{"id":"dev.exact.layout","name":"Example"},"layoutDefaults":"unknown"}"#,
    )
    .unwrap();
    let error = contract::compile_path(&root.join("app.contract")).unwrap_err();
    assert!(error.message.contains("layoutDefaults must be C or D"));
}

#[test]
fn a_dynamic_parent_emits_minimums_only_while_it_is_flex() {
    for display in ["flex", "grid", "block"] {
        let src = format!("component A\n  state display = \"{display}\"\n  view\n    view display=display\n      view testId=\"child\"\n");
        let p = apply(contract::compile(&src).unwrap(), Arm::D).unwrap();
        let k = boot(p, "/", 390.).unwrap();
        let s = k
            .arena()
            .iter_live()
            .find(|&s| k.arena().props(s).str(exact_kernel::PropId::TestId) == Some("child"))
            .unwrap();
        assert_eq!(
            k.arena().style(s).mask.has(StyleId::MinWidth),
            display != "block"
        );
    }
}

#[test]
fn absolute_and_hidden_children_never_receive_an_item_minimum() {
    for (position, display, wanted) in [
        ("absolute", "block", false),
        ("relative", "none", false),
        ("relative", "block", true),
    ] {
        let src=format!("component A\n  state position = \"{position}\"\n  state display = \"{display}\"\n  view\n    row\n      view position=position display=display testId=\"child\"\n");
        let k = boot(
            apply(contract::compile(&src).unwrap(), Arm::D).unwrap(),
            "/",
            390.,
        )
        .unwrap();
        let s = k
            .arena()
            .iter_live()
            .find(|&s| k.arena().props(s).str(exact_kernel::PropId::TestId) == Some("child"))
            .unwrap();
        assert_eq!(k.arena().style(s).mask.has(StyleId::MinWidth), wanted);
    }
}
