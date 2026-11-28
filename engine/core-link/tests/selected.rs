use exact_plan::{ActionsId, Plan, SlotsId, Value};
#[test]
fn selected_bodies_boot_and_refuse_a_foreign_body() {
    let p = contract::compile(include_str!("fixtures/state.contract")).unwrap();
    let bytes = p.encode();
    let p = Plan::decode(&bytes).unwrap();
    let links = exact_core_link::emit(&p).unwrap();
    if let Some(path) = std::env::var_os("EXACT_CORE_LINK_OUTPUT") {
        let dir = std::path::Path::new(&path);
        assert!(dir.is_dir());
        std::fs::write(dir.join("body.expr"), &links).unwrap();
        std::fs::write(dir.join("state.plan"), bytes).unwrap();
    }
    assert!(links.contains("calls::to_string"));
    assert_eq!(links, include_str!("fixtures/body.expr"));
    let mut linked = exact_core_plan::boot_selected(
        &p,
        7,
        Default::default(),
        "/",
        0.,
        include!("fixtures/body.expr"),
    )
    .unwrap();
    linked.action(ActionsId(0), &[]).unwrap();
    assert_eq!(linked.slot(SlotsId(1)), Some(&Value::str("3")));
    assert_eq!(linked.reader().node_at(0).unwrap().text, "3");
    let other =
        contract::compile("component App\n  state n = 7\n  view\n    text n.toString()\n").unwrap();
    assert!(exact_core_plan::boot_selected(
        &other,
        7,
        Default::default(),
        "/",
        0.,
        include!("fixtures/body.expr")
    )
    .err()
    .unwrap()
    .contains("unlinked Contract body"));
}

#[test]
fn unselected_data_refuses_a_plan_with_sources_before_boot() {
    let plan = contract::compile(include_str!("fixtures/products/source.contract")).unwrap();
    let result = exact_core_plan::boot_product::<false>(
        &plan,
        7,
        Default::default(),
        "/",
        0.,
        include!("fixtures/body.expr"),
    );
    assert_eq!(
        result.err().as_deref(),
        Some("select sources in the product's generated links")
    );
}

#[test]
fn a_product_without_sources_reads_an_unissued_mutation() {
    let plan = contract::compile(
        "component App\n  mutation saved as shape string\n  view\n    text `${pending(saved)} ${failed(saved)}`\n",
    )
    .unwrap();
    let linked = exact_core_plan::boot_product::<false>(
        &plan,
        7,
        Default::default(),
        "/",
        0.,
        exact_core_link::DYNAMIC,
    )
    .unwrap();
    assert_eq!(linked.reader().node_at(0).unwrap().text, "false false");
}

/// A direct-slot alias and a literal text take paths that do not run the
/// evaluator; each still refuses a body the product did not link.
#[test]
fn an_alias_and_a_literal_absent_from_the_links_are_refused() {
    let fixture = include_str!("fixtures/state.contract");
    assert_eq!(fixture.matches("  action refresh").count(), 1);
    assert_eq!(fixture.matches("  view\n    text label\n").count(), 1);
    let alias = fixture.replace("  action refresh", "  derive copy = n\n  action refresh");
    let literal = fixture.replace(
        "  view\n    text label\n",
        "  view\n    view\n      text label\n      text \"literal\"\n",
    );
    for source in [alias, literal] {
        let p = contract::compile(&source).unwrap();
        assert!(exact_core_link::admit(&p).unwrap().missing.is_empty());
        exact_core_link::boot(&p, 1, Default::default()).unwrap();
        // Keep the body's selection fixed while the new container selects its solver.
        let mut links = include!("fixtures/body.expr");
        links.layout = exact_core_plan::needs_layout(&p).then_some(exact_core_layout::solve);
        let refused = exact_core_plan::boot_selected(&p, 7, Default::default(), "/", 0., links)
            .err()
            .unwrap();
        assert!(refused.contains("unlinked Contract body"), "{refused}");
    }
}
