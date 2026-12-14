use super::{host, received, Engine, Event, Snapshot, Verdict, VIEWPORT};

#[test]
fn display_empty_guards_reflow_search_and_results_independently() {
    let plan = contract::compile(
        r#"component App:
  state query = "   "
  state items = ["one"]
  action edit:
    query = (query == "   " ? "train" : "   ")
  action refill:
    items = (items.isEmpty() ? ["one"] : [])
  view:
    column:
      view height=24 display=(query.trim().isEmpty() ? "flex" : "none")
      view height=40 display=(items.isEmpty() ? "flex" : "none")
      button "Edit" press=edit
      button "Refill" press=refill
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut check = |engine: &mut exact_core_engine::CoreEngine, y| {
        let ack = received(engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let root = scene.item(scene.tables().roots[0]).unwrap();
        let edit = root.children[2];
        assert_eq!(scene.item(edit).unwrap().node.y, y);
        (edit, root.children[3])
    };
    let (edit, refill) = check(&mut engine, 24.);
    for (node, y) in [(edit, 0.), (refill, 40.), (edit, 64.), (refill, 24.)] {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(check(&mut engine, y), (edit, refill));
    }
}

#[test]
fn display_membership_keeps_the_same_card_on_another_visit() {
    let source = r#"component App:
  state visits = [7, 17]
  state cards = ["peak", "lake"]
  state gap = 7
  state lifted: string[] = []
  action toggle:
    lifted = (lifted.isEmpty() ? ["peak@7", "lake@17"] : [])
  view:
    column:
      for visit in visits key=visit:
        for card in cards key=card:
          view height=24 display=(gap == visit && lifted.includes(`${card}@${visit}`) ? "none" : "flex")
      button "Toggle" press=toggle
"#;
    let plan = contract::compile(source).unwrap();
    let links = exact_core_link::emit(&plan).unwrap();
    assert!(links.contains("calls::to_string"));
    assert!(links.contains("calls::includes"));
    super::check_display_plan([&plan, &plan], &[24., 24., 24., 24.], &[0., 24., 24., 24.]);
}

#[test]
fn display_first_swaps_panels_when_the_list_empties_and_refills() {
    super::check_display_swap(
        include_str!("../../../core-plan/tests/fixtures/display-first.contract"),
        &[24., 0.],
        &[0., 36.],
    );
}

#[test]
fn display_length_guard_reflows_siblings_when_a_list_empties_and_refills() {
    super::check_display_swap(
        r#"component App:
  state items = [1]
  action toggle:
    items = (items.length == 0 ? [1] : [])
  view:
    column:
      view height=24 display=(items.length > 0 ? "flex" : "none")
      button "Toggle" press=toggle
"#,
        &[24.],
        &[0.],
    );
}

#[test]
fn display_length_guard_reflows_siblings_when_a_query_clears_and_refills() {
    super::check_display_swap(
        r#"component App:
  state query = "a"
  action toggle:
    query = (query.length == 0 ? "a" : "")
  view:
    column:
      view height=24 display=(query.length > 0 ? "flex" : "none")
      button "Toggle" press=toggle
"#,
        &[24.],
        &[0.],
    );
}

#[test]
fn display_length_guard_reads_each_callers_query() {
    super::check_display_swap(
        r#"component App:
  state query = "a"
  action toggle:
    query = (query.length == 0 ? "a" : "")
  view:
    column:
      Panel(query="")
      Panel(query=query)
      button "Toggle" press=toggle
component Panel(query: string):
  view:
    view height=24 display=(query.length > 0 ? "flex" : "none")
"#,
        &[0., 24.],
        &[0., 0.],
    );
}

#[test]
fn display_length_guard_reflows_a_retained_row_when_its_item_changes() {
    super::check_display_swap(
        include_str!("../../../core-plan/tests/fixtures/display-length-row.contract"),
        &[24.],
        &[0.],
    );
}

#[test]
fn display_outside_a_region_keeps_its_keyword_when_a_colour_shares_the_name() {
    let source = include_str!("../../../core-plan/tests/fixtures/display-length.contract");
    for guard in ["query.length > 0", r#"query != """#] {
        let plan = contract::compile(&source.replace("query.length > 0", guard)).unwrap();
        let design = |colour| {
            let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan.clone());
            builder.theme_entry("flex", "", colour);
            builder.finish().unwrap()
        };
        let plan = design("#123456");
        let edited = design("#abcdef");
        assert_eq!(plan.structure(), edited.structure());
        exact_core_link::emit(&plan).unwrap();
        super::check_display_plan([&plan, &edited], &[24.], &[0.]);
    }
}

#[test]
fn display_length_guard_needs_the_dynamic_guard_link() {
    let source = r#"component App:
  state query = "a"
  state shown = true
  view:
    view display=(query.length > 0 ? "flex" : "none")
"#;
    let masked = |plan: &exact_plan::Plan| {
        exact_core_engine::CoreEngine::new_with_mask(
            plan,
            1,
            host(VIEWPORT),
            !exact_core_plan::GUARD_CALLS,
        )
    };
    let shown = contract::compile(&source.replace("query.length > 0", "shown")).unwrap();
    masked(&shown).unwrap();
    let trimmed = source.replace("query.length > 0", "query.trim().isEmpty()");
    for guarded in [
        source,
        &trimmed,
        include_str!("../../../core-plan/tests/fixtures/display-includes.contract"),
        include_str!("../../../core-plan/tests/fixtures/display-prefix-suffix.contract"),
        include_str!("../../../core-plan/tests/fixtures/display-index-of.contract"),
        include_str!("../../../core-plan/tests/fixtures/display-first.contract"),
        r#"routes nav:
  home "/"
  cart "/cart"
  notfound
component App:
  view:
    view display=(top(nav).name == "home" ? "flex" : "none")
"#,
    ] {
        let plan = contract::compile(guarded).unwrap();
        exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
        let error = masked(&plan).err().expect("the guard needs GUARD_CALLS");
        assert!(
            error.contains("style-binding.computed"),
            "{guarded}: {error}"
        );
    }
}
