use super::*;
#[test]
fn row_owned_slots_keep_values_and_aliases_through_nested_readers() {
    let source = r#"component App
  view
    column
      for id in [0, 1] key=id
        Row(id=id)
component Row
  props
    id: number
  state count = 0
  state divisor = 1
  action refuse
    count = count + 10
    divisor = 0
  action bump
    count = count + 1
  view
    column
      text `${count}` testId=`count-${id}`
      button press=refuse testId=`refuse-${id}`
        text "refuse"
      for child in [0] key=child
        column
          text `${count}` testId=`reader-${id}`
          button press=bump testId=`nested-${id}`
            text "bump"
      for probe in range(1 / divisor) key=probe
        text "probe"
"#;
    let plan = contract::compile(source).unwrap();
    let mut r = boot(&plan, false);
    let mut full = boot(&plan, true);
    let handles = r.tree.as_ref().unwrap().refusal_handles();
    let values = handles
        .iter()
        .map(|h| format!("{:?}", h.borrow()))
        .collect::<Vec<_>>();
    let b = before(&r);
    let mut failures = BTreeSet::new();
    assert!(press(&mut r, "refuse-0").is_err());
    refusal_observations(&r, &b, &mut failures, "owned/action");
    record(
        &mut failures,
        "owned/action",
        "retained_slot_values",
        handles
            .iter()
            .map(|h| format!("{:?}", h.borrow()))
            .collect::<Vec<_>>()
            == values,
    );
    let after = r.tree.as_ref().unwrap().refusal_handles();
    record(
        &mut failures,
        "owned/action",
        "retained_handle_aliases",
        handles.len() == after.len()
            && handles
                .iter()
                .zip(after)
                .all(|(a, b)| std::rc::Rc::ptr_eq(a, &b)),
    );
    let next = press(&mut r, "nested-0");
    press(&mut full, "nested-0").unwrap();
    record(
        &mut failures,
        "owned/action",
        "nested_reader",
        next.is_ok()
            && equivalent(&r, &full)
            && text(&r, "reader-0") == Some("1".into())
            && text(&r, "reader-1") == Some("0".into()),
    );
    let count = *handles[0].borrow().keys().next().unwrap();
    record(
        &mut failures,
        "owned/action",
        "retained_handle_read",
        handles[0].borrow().get(&count) == Some(&Value::Number(1.0)),
    );
    qualify(failures, include_str!("state-awaited.tsv"));
}
fn press(r: &mut Runner<NoData>, id: &str) -> Result<CommitReceipt, RunnerError> {
    let k = r.kernel.find_first_by_test_id(id).unwrap();
    let v = r.kernel.node_by_key(k).unwrap().id;
    r.dispatch(v, Event::Press)
}
#[test]
fn window_pins_reuse_apply_and_edge_tails() {
    let plan = contract::compile(&faults::fixture()).unwrap();
    let mut failures = BTreeSet::new();
    for point in ["rebind", "apply", "deferred_edge", "held_edge", "into_view"] {
        let mut r = boot(&plan, false);
        r.set_row_reuse(true);
        measured_rows(&mut r);
        let c = r.collections()[0].clone();
        let pin = c.rows[0].view;
        feedback(&mut r, 800.0, Some(pin));
        assert!(
            r.collections()[0].rows.iter().any(|row| row.view == pin),
            "outside pin must stay mounted"
        );
        match point {
            "into_view" => drop(r.act("seek", vec![]).unwrap()),
            "deferred_edge" => r.deferred_edges.push((c.view, vec![])),
            "held_edge" => r.held_edges.push(c.view),
            "apply" => r.reorder_ops.push(exact_kernel::Op::SetProp {
                id: c.view,
                prop: exact_kernel::PropId::TestId,
                value: exact_kernel::PropValue::Str("prefix".into()),
            }),
            _ => {}
        }
        let b = before(&r);
        let f = faults::arm(&mut r, point, 0);
        let result = if point == "rebind" {
            let c = r.collections()[0].clone();
            r.collection_feedback(CollectionFeedback {
                view: c.view,
                revision: c.revision,
                scroll_sequence: c.scroll_sequence + 1,
                offset: 1600.0,
                port_main: 60.0,
                port_cross: 320.0,
                cross: 320.0,
                padding: [0.0; 2],
                measurements: vec![],
                focus_view: Some(pin),
                interaction_view: None,
            })
            .and_then(|a| a.error.map_or(Ok(()), Err))
        } else {
            let action = if point == "into_view" {
                "seekOther"
            } else {
                "edit"
            };
            r.act(action, vec![]).map(|_| ())
        };
        assert!(result.is_err(), "{point} must refuse");
        assert!(f.borrow().hits > 0, "{point} checkpoint not reached");
        r.refusal_fault = None;
        let case = format!("window/{point}");
        refusal_observations(&r, &b, &mut failures, &case);
        record(
            &mut failures,
            &case,
            "next_ordinary_apply",
            r.act("read", vec![]).is_ok(),
        );
    }
    collection::tests::ordinary_turn_wakes_each_edge_tail_once_per_collection();
    for observation in include_str!("window-not-reachable.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        assert!(failures.remove(observation), "{observation}");
    }
    qualify(failures, include_str!("window-awaited.tsv"));
    let mut r = boot_measured(&plan, false);
    let live = r.live_times.refusal_bytes();
    let batch = r.batch;
    r.reorder_ops
        .push(exact_kernel::Op::DestroyView { id: u32::MAX });
    let error = r.act("edit", vec![]).unwrap_err();
    assert!(format!("{error:?}").contains("UnknownView"));
    assert_eq!(r.live_times.refusal_bytes(), live);
    assert_eq!(r.batch, batch);
}
#[test]
fn absorbed_trap_then_structural_refusal_keeps_retry_and_queued_request() {
    let mut failures = BTreeSet::new();
    let restored = |seeks: &[crate::instance::collection::IntoView]| {
        seeks
            .iter()
            .map(|r| &r.key)
            .eq([&Value::Number(70.0), &Value::Number(90.0)])
    };
    assert!(!restored(&[seek(80)]), "keeping the action seek must fail");
    assert!(!restored(&[seek(90), seek(70)]), "reversed prefix escaped");
    for property in [true, false] {
        let binding = if property {
            "text `${range(1 / bad).length + tick * 0}` testId=\"bad\""
        } else {
            "text \"style\" font-size=(range(1 / bad).length * 16 + tick * 0) testId=\"bad\""
        };
        let source=format!("component App\n  state bad = 1\n  state hard = 1\n  state tick = 0\n  action absorb\n    bad = 0\n    tick = tick + 1\n  action refuse\n    tick = tick + 1\n    hard = 0\n    scrollIntoView(\"feed\", 80)\n  action retry\n    tick = tick + 1\n  action repair\n    bad = 1\n    hard = 1\n  action both\n    bad = 0\n    hard = 0\n  view\n    column\n      text `${{tick}}` testId=\"tick\"\n      {binding}\n      list id=\"feed\" virtualized=true height=60 estimated-item-height=20\n        for i in range(100) key=i\n          text `${{i}}`\n      for probe in range(1 / hard) key=probe\n        text \"probe\"\n");
        let plan = contract::compile(&source).unwrap();
        // A binding that traps and is absorbed, then a refusal, in one turn.
        let (mut r, mut full) = (boot(&plan, false), boot(&plan, true));
        let b = before(&r);
        assert!(r.act("both", vec![]).is_err());
        refusal_observations(&r, &b, &mut failures, &format!("absorbed/{property}/both"));
        let mut r = boot(&plan, false);
        let ar = r.act("absorb", vec![]).unwrap();
        let br = full.act("absorb", vec![]).unwrap();
        assert!(equivalent(&r, &full));
        assert_eq!(format!("{ar:?}"), format!("{br:?}"));
        assert_eq!(text(&r, "tick"), Some("1".into()));
        let diagnostics = r.journal().filter(|s| s.contains("; unset")).count();
        r.act("retry", vec![]).unwrap();
        full.act("retry", vec![]).unwrap();
        assert_eq!(
            r.journal().filter(|s| s.contains("; unset")).count(),
            diagnostics
        );
        r.into_view.extend([seek(70), seek(90)]);
        full.into_view.extend([seek(70), seek(90)]);
        let b = before(&r);
        assert!(format!("{:?}", r.act("refuse", vec![]).unwrap_err()).contains("RangeCount"));
        let case = format!("absorbed/{property}");
        refusal_observations(&r, &b, &mut failures, &case);
        let mut check = |name, holds| record(&mut failures, &case, name, holds);
        check("queued_request_retained", restored(&r.into_view));
        let next = r.act("retry", vec![]);
        full.act("retry", vec![]).unwrap();
        let retried = next.is_ok()
            && equivalent(&r, &full)
            && text(&r, "tick") == Some("3".into())
            && r.journal().filter(|s| s.contains("; unset")).count() == diagnostics;
        check("absorbed_retry", retried);
        check("repair_binding", r.act("repair", vec![]).is_ok());
    }
    qualify(failures, include_str!("absorbed-awaited.tsv"));
}
#[test]
fn tab_opening_uses_the_runner_entry() {
    let source = r#"routes nav
  tab a "/"
  tab b "/b"
component App
  view
    main navigationKey=`${top(nav).id}` navigationBack="back"
      column
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}`
            for e in t.stack key=e.id
              column navigationKey=`${e.id}`
                text e.name
      row role="tablist"
        button role="tab" aria-controls="panel-a" aria-selected=true
          text "A"
        button role="tab" aria-controls="panel-b" aria-selected=false
          text "B"
"#;
    let plan = contract::compile(source).unwrap();
    let mut r = boot(&plan, false);
    let panels = r.unopened_tabs().to_vec();
    assert!(!panels.is_empty());
    let b = before(&r);
    let f = faults::arm(&mut r, "tabs", 0);
    assert!(r.build_tabs(&panels).is_err());
    assert_eq!(f.borrow().hits, 1);
    let mut failures = BTreeSet::new();
    refusal_observations(&r, &b, &mut failures, "fault/tabs");
    qualify(failures, include_str!("tabs-awaited.tsv"));
}
