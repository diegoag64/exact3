use super::*;
pub(super) fn fixture() -> String {
    r#"component App
  state rows = [0, 1, 2]
  state feed = range(100)
  state shown = false
  state size = 16
  state tick = 0
  action edit
    rows = [1, 3, 2, 0]
    feed = [-1].concat(feed)
    shown = true
    size = 22
    tick = tick + 1
  action read
    tick = tick + 1
  action seek
    scrollIntoView("feed", 80)
  action seekOther
    scrollIntoView("feed", 90, block="end")
  view
    column font-size=size
      text "constant"
      text `${tick}` testId="tick"
      time datetime=(tick * 60000) format="timer" testId="time"
      for j in rows key=j
        text `${j}`
      if shown
        Counter()
      list id="feed" virtualized=true height=60 estimated-item-height=20
        for j in feed key=j
          text `${j}` font-size=size
component Counter
  state count = 1
  view
    column
      text `${count}`
      list virtualized=true height=20 estimated-item-height=20
        for v in [0] key=v
          text "nested"
"#
    .into()
}
pub(super) fn arm(
    r: &mut Runner<NoData>,
    point: &'static str,
    skip: usize,
) -> std::rc::Rc<std::cell::RefCell<crate::instance::RefusalFault>> {
    let f = std::rc::Rc::new(std::cell::RefCell::new(crate::instance::RefusalFault {
        point,
        skip,
        hits: 0,
        operations: Vec::new(),
    }));
    r.refusal_fault = Some(f.clone());
    f
}
#[test]
fn fault_boundaries() {
    let mut failures = BTreeSet::new();
    for (point, skip, action) in [
        ("create", 1, "edit"),
        ("bindings", 2, "edit"),
        ("each_move", 0, "edit"),
        ("switch", 0, "edit"),
        ("owned_state", 0, "edit"),
        ("list_options", 0, "edit"),
        ("list_rekey", 0, "edit"),
        ("list_window", 0, "edit"),
        ("typography", 0, "edit"),
        ("into_view", 0, "seek"),
        ("handoff", 0, "edit"),
    ] {
        let plan = contract::compile(&fixture()).unwrap();
        let mut r = boot(&plan, false);
        measured_rows(&mut r);
        let b = before(&r);
        let f = arm(&mut r, point, skip);
        let result = r.act(action, vec![]);
        assert!(
            format!("{:?}", result.expect_err(point)).contains(point),
            "{point}"
        );
        assert!(
            f.borrow().hits > skip,
            "checkpoint was not reached: {point}"
        );
        r.refusal_fault = None;
        refusal_observations(&r, &b, &mut failures, &format!("fault/{point}"));
        let mut full = boot(&plan, true);
        measured_rows(&mut full);
        let next = r.act("read", vec![]);
        full.act("read", vec![]).unwrap();
        record(
            &mut failures,
            &format!("fault/{point}"),
            "following_read",
            next.is_ok() && equivalent(&r, &full),
        );
        let mut a = boot(&plan, false);
        let mut b = boot(&plan, true);
        measured_rows(&mut a);
        measured_rows(&mut b);
        let ar = a.act(action, vec![]).unwrap();
        let br = b.act(action, vec![]).unwrap();
        assert!(equivalent(&a, &b), "{point}: no-fault control");
        assert_eq!(format!("{ar:?}"), format!("{br:?}"));
    }
    qualify(failures, include_str!("faults-awaited.tsv"));
}
#[test]
fn later_document_phase_restores_the_ordinary_edit() {
    let mut failures = BTreeSet::new();
    for nested in [false, true] {
        let request = if nested {
            "scrollIntoView(\"inner\", 80, row=80)"
        } else {
            "scrollIntoView(\"feed\", 80)"
        };
        let body = if nested {
            "          list id=\"inner\" virtualized=true height=60 estimated-item-height=20\n            for child in range(100) key=child\n              column\n                text `${child}`\n                for probe in range(1 / (j == 80 and child == 80 ? divisor : 1)) key=probe\n                  text \"probe\"\n"
        } else {
            "          column\n            text `${j}`\n            for probe in range(1 / (j == 80 ? divisor : 1)) key=probe\n              text \"probe\"\n"
        };
        let source=format!("component App\n  state label = \"old\"\n  state divisor = 1\n  action edit(bad: bool)\n    label = \"new\"\n    divisor = bad ? 0 : 1\n    {request}\n  action read\n    label = \"read\"\n  view\n    column\n      text label testId=\"label\"\n      list id=\"feed\" virtualized=true height=60 estimated-item-height=20\n        for j in range(100) key=j\n{body}");
        let plan = contract::compile(&source).unwrap();
        let mut r = boot(&plan, false);
        measured_rows(&mut r);
        let b = before(&r);
        let error = r.act("edit", vec![Value::Bool(true)]).unwrap_err();
        assert!(format!("{error:?}").contains("RangeCount"), "{error:?}");
        let case = if nested {
            "phase/nested"
        } else {
            "phase/outer"
        };
        refusal_observations(&r, &b, &mut failures, case);
        let mut full = boot(&plan, true);
        measured_rows(&mut full);
        let valid = r.act("read", vec![]);
        full.act("read", vec![]).unwrap();
        record(
            &mut failures,
            case,
            "following_read",
            valid.is_ok() && equivalent(&r, &full) && text(&r, "label") == Some("read".into()),
        );
        let mut a = boot(&plan, false);
        let mut full = boot(&plan, true);
        measured_rows(&mut a);
        measured_rows(&mut full);
        let ar = a.act("edit", vec![Value::Bool(false)]).unwrap();
        let br = full.act("edit", vec![Value::Bool(false)]).unwrap();
        assert!(equivalent(&a, &full));
        assert_eq!(format!("{ar:?}"), format!("{br:?}"));
        assert_eq!(text(&a, "label"), Some("new".into()));
    }
    qualify(failures, include_str!("phases-awaited.tsv"));
}
#[test]
fn identity_probe_has_its_own_session() {
    let plan = contract::compile(&fixture()).unwrap();
    let mut r = boot(&plan, false);
    measured_rows(&mut r);
    let id = r.ids.refusal_next_mount();
    arm(&mut r, "create", 1);
    assert!(r.act("edit", vec![]).is_err());
    r.refusal_fault = None;
    // An independent allocation probe, outside the recovery sequence.
    let mut allocated = None;
    let next = r.update_tree(false, |tree, u| {
        allocated = Some(tree.refusal_probe_mount(u)?);
        Ok(())
    });
    let mut failures = BTreeSet::new();
    record(
        &mut failures,
        "identity/second_create",
        "same_next_node",
        next.is_ok() && allocated == Some(id),
    );
    let mut control = boot(&plan, false);
    measured_rows(&mut control);
    let mut reference = None;
    control
        .update_tree(false, |tree, u| {
            reference = Some(tree.refusal_probe_mount(u)?);
            Ok(())
        })
        .unwrap();
    record(
        &mut failures,
        "identity/second_create",
        "same_next_node_key",
        allocated.and_then(|id| r.kernel.arena().key_of(id))
            == reference.and_then(|id| control.kernel.arena().key_of(id)),
    );
    qualify(failures, include_str!("identity-awaited.tsv"));
}
#[test]
fn seeds_are_refused_by_the_same_observers() {
    let plan = contract::compile("component App\n  state shown = false\n  action refuse\n  action edit\n    shown = true\n  view\n    column\n      text \"constant\"\n      if shown\n        text \"new\"\n")
        .unwrap();
    for seed in ["kernel", "identity", "slots", "node", "document", "effect"] {
        let mut r = boot(&plan, false);
        let b = before(&r);
        let fault = arm(&mut r, "handoff", 0);
        assert!(r
            .act(if seed == "kernel" { "edit" } else { "refuse" }, vec![])
            .is_err());
        r.refusal_fault = None;
        let mut plain = BTreeSet::new();
        refusal_observations(&r, &b, &mut plain, "seed");
        let assertion = match seed {
            "kernel" => {
                let ops = fault.borrow().operations.clone();
                assert!(ops.len() > 1);
                r.kernel.apply(0, r.batch + 1, &ops[..1]).unwrap();
                "kernel_bytes"
            }
            "identity" => {
                r.ids.refusal_burn();
                "allocator_all_fields"
            }
            "slots" => {
                r.slots.push(Value::Number(123.0));
                "root_slots"
            }
            "node" => {
                r.tree.as_mut().unwrap().refusal_touch();
                "retained_tree"
            }
            "document" => {
                r.kernel
                    .begin_document_commit(0, r.batch + 1, &[], None)
                    .unwrap();
                "following_read"
            }
            "effect" => {
                let (name, args, source) = ("setScheme".into(), vec![Value::str("dark")], None);
                r.commands.push(crate::Command { name, args, source });
                "side_channels"
            }
            _ => unreachable!(),
        };
        assert!(
            !plain.contains(&format!("seed\t{assertion}")),
            "seed must add a distinct failure"
        );
        let mut mutated = BTreeSet::new();
        refusal_observations(&r, &b, &mut mutated, "seed");
        let read = r.act("refuse", vec![]).is_ok();
        record(&mut mutated, "seed", "following_read", read);
        assert!(
            mutated.contains(&format!("seed\t{assertion}")),
            "{seed} escaped acceptance observer"
        );
        assert!(
            check_awaited(&mutated, &plain).is_err(),
            "seed escaped the same acceptance path"
        );
    }
}
