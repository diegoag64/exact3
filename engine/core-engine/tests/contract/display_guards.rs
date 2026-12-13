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
fn display_first_swaps_panels_when_the_list_empties_and_refills() {
    super::check_display_swap(include_str!(
        "../../../core-plan/tests/fixtures/display-first.contract"
    ));
}
