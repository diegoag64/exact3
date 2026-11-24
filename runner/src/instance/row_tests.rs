use super::*;
use crate as exact_runner;
use exact_kernel::PropId;
use std::time::Instant;

#[path = "../../tests/it/incremental_rows.rs"]
#[allow(
    dead_code,
    reason = "The incremental suite exercises all generated edits."
)]
mod rows;

fn seed(point: &'static str) -> Rc<RefCell<crate::instance::RefusalFault>> {
    Rc::new(RefCell::new(crate::instance::RefusalFault {
        point,
        skip: 0,
        hits: 0,
        operations: Vec::new(),
    }))
}

const PROGRAM: &str = r#"component App
  state size = 0
  state outer = 0
  state unrelated = 0
  view
    column
      text `${unrelated}`
      for item in range(size) key=item
        Counter(item=item, outer=outer)
component Counter
  props
    item: number
    outer: number
  state local = 0
  view
    text `${local}:${outer}` testId=`row-${item}`
"#;

#[derive(Clone, Copy)]
enum Change {
    Local,
    Outer,
    Unrelated,
    LocalAndUnrelated,
    TwoRows,
}

fn run(
    plan: &Plan,
    size: usize,
    position: usize,
    change: Change,
    fault: Option<&'static str>,
) -> Result<usize, String> {
    let outer = matches!(change, Change::Outer);
    let both = matches!(change, Change::TwoRows);
    let local = matches!(
        change,
        Change::Local | Change::LocalAndUnrelated | Change::TwoRows
    );
    let unrelated = matches!(change, Change::Unrelated | Change::LocalAndUnrelated);
    let sites = SiteIndex::new(plan);
    let strings = vm::intern(plan);
    let slots = [
        Value::Number(size as f64),
        Value::Number(0.0),
        Value::Number(0.0),
    ];
    let env = Env {
        demand: None,
        plan,
        strings: &strings,
        router: None,
        lists: None,
        format: None,
        geometry: None,
        slots: &slots,
        derives: &[],
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
    };
    let mut ids = Ids::default();
    let mut kernel = Kernel::with_monospace();
    let mut create = Update::new(env, &sites, &mut ids);
    let mut tree = Tree::create(&mut create).unwrap();
    kernel.apply(0, 1, &create.ops).unwrap();
    drop(create);
    let pressed = format!("row-{position}");
    let view = |kernel: &Kernel, target: &str| {
        let key = kernel.find_first_by_test_id(target).unwrap();
        kernel.node_by_key(key).unwrap().id
    };
    let target = view(&kernel, &pressed);
    let sibling_position = usize::from(position == 0);
    let sibling = view(&kernel, &format!("row-{sibling_position}"));
    let mut row_writes = RowWrites::default();
    let mut lookup = 0;
    let start = Instant::now();
    for (target, changed) in [(target, local), (sibling, both)] {
        if changed {
            let (_, frames) = tree
                .find(
                    target,
                    |v| kernel.node(v).and_then(|n| n.parent),
                    &mut lookup,
                )
                .unwrap();
            let row = frames.iter().rev().find_map(|f| f.row.as_ref()).unwrap();
            let slot = *row.borrow().keys().next().unwrap();
            row.borrow_mut().insert(slot, Value::Number(1.0));
            let recorded = if target == sibling && fault == Some("drop second scope") {
                &[][..]
            } else {
                &frames[..]
            };
            row_writes.record(recorded, row, slot);
        }
    }
    let slots = [
        slots[0].clone(),
        Value::Number(u8::from(outer).into()),
        Value::Number(u8::from(unrelated).into()),
    ];
    let mut update = Update::new(
        Env {
            slots: &slots,
            ..env
        },
        &sites,
        &mut ids,
    );
    update.rows = row_writes;
    update.refusal_fault = fault.map(seed);
    tree.update(&mut update).unwrap();
    let elapsed = start.elapsed();
    let visited = update.work.rows_scanned;
    kernel.apply(0, 2, &update.ops).unwrap();
    let want = if outer {
        size
    } else {
        usize::from(local) + usize::from(both)
    };
    eprintln!("size={size} position={position} local={local} outer={outer} unrelated={unrelated} lookup={lookup} visits={visited} bound={want} elapsed={elapsed:?}");
    for (view, changed) in [(target, local), (sibling, both)] {
        let want = format!("{}:{}", u8::from(changed), u8::from(outer));
        let node = kernel.node(view).unwrap();
        let actual = node.props.str(PropId::Text).unwrap();
        if actual != want {
            return Err(format!("stale text: expected {want}, got {actual}"));
        }
    }
    if visited != want {
        return Err(format!("row visits: expected {want}, got {visited}"));
    }
    Ok(lookup)
}

#[test]
#[ignore = "attached dispatch still searches retained rows"]
fn attached_lookup_compares_one_row_at_every_position() {
    let plan = contract::compile(PROGRAM).unwrap();
    let readings = [10, 10_000].map(|size| {
        [0, size / 2, size - 1]
            .map(|position| run(&plan, size, position, Change::Local, None).unwrap())
    });
    assert_eq!(readings, [[1, 1, 1]; 2]);
}

#[test]
fn one_turn_visits_only_rows_whose_inputs_changed() {
    let plan = contract::compile(PROGRAM).unwrap();
    let mut failures = Vec::new();
    for size in [10, 10_000] {
        for change in [
            Change::Local,
            Change::Outer,
            Change::Unrelated,
            Change::LocalAndUnrelated,
            Change::TwoRows,
        ] {
            for position in [0, size / 2, size - 1] {
                if let Err(error) = run(&plan, size, position, change, None) {
                    failures.push(error);
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn row_visit_acceptance_refuses_a_stale_row_and_excess_visits() {
    let plan = contract::compile(PROGRAM).unwrap();
    for (change, seed, diagnostic) in [
        (Change::Local, "skip written row", "stale text"),
        (Change::Local, "visit every row", "row visits"),
        (Change::TwoRows, "drop second scope", "stale text"),
    ] {
        let error = run(&plan, 10, 0, change, Some(seed)).unwrap_err();
        eprintln!("{error}");
        assert!(error.starts_with(diagnostic), "{error}");
    }
}

struct Data;

impl crate::DataSource for Data {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, crate::DataError> {
        assert_eq!(source, "echo");
        Ok(args[0].clone())
    }
}

type Runner = crate::Runner<Data>;

fn boot(source: &str) -> Runner {
    Runner::boot(
        contract::compile(source).unwrap(),
        Data,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn view(r: &Runner, id: &str) -> ViewId {
    let key = r.kernel().find_first_by_test_id(id).unwrap();
    r.kernel().node_by_key(key).unwrap().id
}

fn text(r: &Runner, id: &str) -> String {
    let node = r.kernel().node(view(r, id)).unwrap();
    node.props.str(PropId::Text).unwrap().into()
}

fn tap(r: &mut Runner, id: &str) {
    r.dispatch(view(r, id), crate::Event::Press).unwrap();
}

const NESTED: &str = r#"component App
  state open = true
  view
    column
      if open
        for a in [0, 1] key=a
          Outer(a=a)
component Outer
  props
    a: number
  state shared = 0
  state unread = 0
  action update
    shared = shared + 1
  action quiet
    unread = unread + 1
  view
    column
      button "Shared" press=update testId=`outer-${a}`
      button "Quiet" press=quiet testId=`quiet-${a}`
      text `${unread}` testId=`unread-${a}`
      for b in [0, 1, 2] key=b
        Inner(a=a, b=b, shared=shared)
component Inner
  props
    a: number
    b: number
    shared: number
  state local = 0
  action update
    local = local + 1
  view
    button press=update testId=`inner-${a}-${b}`
      text `${local}:${shared}` testId=`text-${a}-${b}`
"#;

#[test]
fn inner_write_follows_its_outer_row_under_a_conditional_and_component() {
    let mut r = boot(NESTED);
    tap(&mut r, "inner-0-0");
    assert_eq!(text(&r, "text-0-0"), "1:0");
    assert_eq!(text(&r, "text-0-1"), "0:0");
    assert_eq!(text(&r, "text-1-0"), "0:0");
    // Two frame lookups, then one outer and one inner row update.
    assert_eq!(r.last_instance_work().rows_scanned, 4);
}

#[test]
fn enclosing_row_write_fans_out_only_to_the_inner_list_that_reads_it() {
    let mut r = boot(NESTED);
    tap(&mut r, "outer-0");
    for (id, expected) in [
        ("text-0-0", "0:1"),
        ("text-0-2", "0:1"),
        ("text-1-0", "0:0"),
    ] {
        assert_eq!(text(&r, id), expected);
    }
    assert_eq!(r.last_instance_work().rows_scanned, 5); // lookup, outer, three inner
    tap(&mut r, "quiet-0");
    assert_eq!(text(&r, "unread-0"), "1");
    assert_eq!(text(&r, "text-0-0"), "0:1");
    assert_eq!(r.last_instance_work().rows_scanned, 2); // lookup and outer
}

#[test]
fn keyed_reorder_keeps_state_and_addresses_the_new_position() {
    moved_press();
}

#[test]
#[ignore = "dispatch still compares the preceding rows after a keyed move"]
fn moved_row_dispatch_compares_one_row() {
    assert_eq!(moved_press(), 2);
}

fn moved_press() -> usize {
    let mut r = boot(
        r#"component App
  state items = [1, 2, 3]
  state guard = 1
  action reorder
    items = [2, 3, 1]
  action refuse
    items = [2, 3, 1]
    guard = 0
  action abort
    items = [2, 3, 1]
    guard = 1 / (guard - 1)
  view
    column
      button "Move" press=reorder testId="move"
      button "Refuse" press=refuse testId="refuse-move"
      button "Abort" press=abort testId="abort-move"
      for item, position in items key=item
        Counter(item=item, position=position)
      for i in range(1 / guard) key=i
        text "Kept"
component Counter
  props
    item: number
    position: number
  state local = 0
  action update
    local = local + 1
  view
    button press=update testId=`row-${item}`
      text `${local}:${position}` testId=`text-${item}`
"#,
    );
    let kept = view(&r, "row-1");
    let before = r.kernel().export(None).unwrap();
    for failed in ["refuse-move", "abort-move"] {
        assert!(r.dispatch(view(&r, failed), crate::Event::Press).is_err());
        assert_eq!(r.kernel().export(None).unwrap(), before);
    }
    tap(&mut r, "row-1");
    assert_eq!(r.last_instance_work().rows_scanned, 2);
    tap(&mut r, "move");
    assert_eq!(view(&r, "row-1"), kept);
    assert_eq!(text(&r, "text-1"), "1:2");
    tap(&mut r, "row-1");
    assert_eq!(text(&r, "text-1"), "2:2");
    assert_eq!(text(&r, "text-2"), "0:0");
    r.last_instance_work().rows_scanned
}

#[test]
#[ignore = "nested dispatch still compares the preceding rows in each scope"]
fn a_press_in_the_last_nested_row_compares_one_row_per_scope() {
    let readings = [(2, 8), (8, 64)].map(|(groups, rows)| {
        let mut r = boot(
            &NESTED
                .replace("[0, 1] key=a", &format!("range({groups}) key=a"))
                .replace("[0, 1, 2] key=b", &format!("range({rows}) key=b")),
        );
        let pressed = format!("inner-{}-{}", groups - 1, rows - 1);
        let target = view(&r, &pressed);
        let start = Instant::now();
        r.dispatch(target, crate::Event::Press).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(
            text(&r, &format!("text-{}-{}", groups - 1, rows - 1)),
            "1:0"
        );
        assert_eq!(text(&r, "text-0-0"), "0:0");
        let work = r.last_instance_work().rows_scanned;
        eprintln!(
            "groups={groups} rows={rows}, lookup plus retained visits={work}, elapsed={elapsed:?}"
        );
        work
    });
    assert_eq!(readings, [4, 4]);
}

#[test]
fn rows_see_a_resource_updated_by_a_timer() {
    let mut r = boot(
        r#"component App
  state count = 0
  resource data = echo(count) as shape number else empty()
  action tick
    count = count + 1
  task start mount
    after(10, tick)
  view
    column
      for i in [0, 1, 2] key=i
        text `${data}` testId=`row-${i}`
"#,
    );
    assert_eq!(text(&r, "row-0"), "0");
    r.advance(10.0).unwrap();
    for id in ["row-0", "row-1", "row-2"] {
        assert_eq!(text(&r, id), "1");
    }
    assert_eq!(r.last_instance_work().rows_scanned, 3);
}

#[test]
fn refused_row_update_restores_its_slots_and_previous_binding() {
    assert_eq!(retry_refused_binding(false), "0");
    let stale = retry_refused_binding(true);
    eprintln!("seeded cache rollback left the retry showing {stale}; expected 0");
    assert_eq!(stale, "1");
}

fn retry_refused_binding(skip_restore: bool) -> String {
    let mut r = boot(
        r#"component App
  view
    column
      for i in [0, 1] key=i
        Counter(i=i)
component Counter
  props
    i: number
  state value = 1
  state guarded = true
  action refuse
    value = 0
  action abort
    value = 1 / (value - 1)
  action retry
    value = value - 1
    guarded = false
  view
    column
      button "Refuse" press=refuse testId=`refuse-${i}`
      button "Abort" press=abort testId=`abort-${i}`
      button "Retry" press=retry testId=`retry-${i}`
      text `${value}` testId=`text-${i}`
      for unused in range(guarded and value == 0 ? 1 / value : 1) key=unused
        text "Kept"
"#,
    );
    let before = r.kernel().export(None).unwrap();
    if skip_restore {
        r.seed_instance(seed("skip binding undo"));
    }
    for id in ["refuse-0", "abort-0"] {
        assert!(
            r.dispatch(view(&r, id), crate::Event::Press).is_err(),
            "{id}"
        );
        assert_eq!(r.kernel().export(None).unwrap(), before);
        assert_eq!(text(&r, "text-0"), "1");
        assert_eq!(text(&r, "text-1"), "1");
    }
    tap(&mut r, "retry-0");
    assert_eq!(text(&r, "text-1"), "1");
    text(&r, "text-0")
}

#[test]
fn a_row_component_keeps_state_when_its_device_resource_changes() {
    let mut r = boot(
        r#"shape Viewport
  width: number
component App
  view
    column
      for i in [0, 1, 2] key=i
        Counter(i=i)
component Counter
  props
    i: number
  resource viewport = exactViewport() as shape Viewport
  state count = 0
  action update
    count = count + 1
  view
    button press=update testId=`hit-${i}`
      text `${count}:${viewport.width}` testId=`row-${i}`
"#,
    );
    tap(&mut r, "hit-0");
    r.set_viewport(320.0, 640.0).unwrap();
    assert_eq!(text(&r, "row-0"), "1:320");
    assert_eq!(text(&r, "row-1"), "0:320");
    assert_eq!(r.last_instance_work().rows_scanned, 3);
    tap(&mut r, "hit-0");
    assert_eq!(text(&r, "row-0"), "2:320");
    assert_eq!(r.last_instance_work().rows_scanned, 2); // lookup and update
}

#[test]
fn detached_focusout_updates_the_retained_row_after_reorder() {
    let mut r = boot(
        r#"component App
  state items = [0, 1]
  state shown = true
  action move
    items = [1, 0]
    shown = false
  view
    column
      for item in items key=item
        Counter(item=item, shown=shown, move=move)
component Counter
  props
    item: number
    shown: bool
    move: action
  state count = 0
  action leave
    count = count + 1
  view
    column
      text `${count}` testId=`count-${item}`
      if shown
        column focusout=leave testId=`wrap-${item}`
          input aria-label="Field" blur=move testId=`field-${item}`
"#,
    );
    let wrapper = view(&r, "wrap-0");
    r.dispatch(view(&r, "field-0"), crate::Event::Blur).unwrap();
    assert!(r.kernel().node(wrapper).is_none());
    r.dispatch(
        wrapper,
        crate::Event::Focusout {
            target: "field-0".into(),
            related_target: None,
        },
    )
    .unwrap();
    assert_eq!(text(&r, "count-0"), "1");
    assert_eq!(text(&r, "count-1"), "0");
}

#[test]
fn an_attached_press_does_not_search_a_sibling_list_instance() {
    assert_eq!(sibling_searches(None), [0, 0]);
    assert_eq!(sibling_searches(Some("search sibling list")), [8, 448]);
}

fn sibling_searches(seed: Option<&'static str>) -> [isize; 2] {
    [(2, 8), (8, 64)].map(|(groups, rows)| {
        let mut r = boot(&format!(
            r#"component App
  state items = range({rows})
  view
    column
      for outer in [0] key=outer
        Outer(items=items)
component Outer
  props
    items: number[]
  state shared = 0
  action bump
    shared = shared + 1
  view
    column
      text `${{shared}}` testId="shared"
      for group in range({groups}) key=group
        column
          for item in shared >= 0 ? items : [] key=item
            Inner(group=group, item=item, bump=bump)
component Inner
  props
    group: number
    item: number
    bump: action
  state count = 0
  action press
    count = count + 1
    bump()
  view
    button press=press testId=`button-${{group}}-${{item}}`
      text `${{count}}` testId=`count-${{group}}-${{item}}`
"#,
        ));
        if let Some(point) = seed {
            r.seed_instance(self::seed(point));
        }
        let start = Instant::now();
        tap(&mut r, "button-0-0");
        let elapsed = start.elapsed();
        assert_eq!(text(&r, "shared"), "1");
        assert_eq!(text(&r, "count-0-0"), "1");
        assert_eq!(text(&r, "count-1-0"), "0");
        let scanned = r.last_instance_work().rows_scanned;
        eprintln!("groups={groups} rows={rows} scanned={scanned} elapsed={elapsed:?}");
        // Three lookups and three targeted updates. The enclosing write also
        // visits the other groups to check their subjects.
        scanned as isize - (groups + 5)
    })
}

#[cfg(all(exact_canvas_draw, exact_native))]
#[test]
fn a_refused_cancel_leaves_no_row_write_for_the_next_press() {
    refused_cancel_followup(None).unwrap();
}

#[cfg(all(exact_canvas_draw, exact_native))]
#[test]
fn cancel_acceptance_refuses_leaked_and_discarded_writes() {
    for (point, expected) in [
        (
            "keep refused writes",
            "next press compared or visited [4, 4] rows",
        ),
        ("discard accepted writes", "stale text: expected 1, got 0"),
    ] {
        let error = refused_cancel_followup(Some(point)).unwrap_err();
        eprintln!("{point}: {error}");
        assert_eq!(error, expected);
    }
}

#[cfg(all(exact_canvas_draw, exact_native))]
fn refused_cancel_followup(fault: Option<&'static str>) -> Result<(), String> {
    let plan = contract::compile(
        r#"component App
  view
    column
      input id="target" aria-label="Target"
      for item in [0, 1] key=item
        Counter(item=item)
component Counter
  props
    item: number
  state count = 0
  action increment
    count = count + 1
  action refuse
    count = count + 1
    focus("target")
  view
    column
      dialog cancel=refuse aria-label="Dialog" testId=`dialog-${item}`
        text "Close"
      button press=increment testId=`button-${item}`
        text `${count}` testId=`count-${item}`
"#,
    )
    .unwrap();
    let mut scanned = Vec::new();
    for earlier_press in [false, true] {
        let mut r = Runner::boot_with_canvas_draws(
            crate::RunnerLinks::ALL,
            plan.clone(),
            Data,
            Kernel::with_monospace(),
            Default::default(),
            "/",
            &Default::default(),
        )
        .unwrap();
        if let Some(point) = fault {
            r.seed_instance(seed(point));
        }
        if earlier_press {
            tap(&mut r, "button-1");
        }
        let before = r.kernel().export(None).unwrap();
        let refusal = r.dispatch_canvas_cancel(view(&r, "dialog-0")).unwrap_err();
        assert!(
            matches!(refusal, crate::RunnerError::InvalidValue { event: "cancel", reason } if reason.contains("native cancel command `focus`"))
        );
        assert_eq!(r.kernel().export(None).unwrap(), before);
        tap(&mut r, "button-1");
        assert_eq!(text(&r, "count-0"), "0");
        let want = if earlier_press { "2" } else { "1" };
        let actual = text(&r, "count-1");
        if actual != want {
            return Err(format!("stale text: expected {want}, got {actual}"));
        }
        let rows = r.last_instance_work().rows_scanned;
        eprintln!(
            "prior accepted press={earlier_press}, next press compared or visited {rows} rows"
        );
        scanned.push(rows);
    }
    if scanned != [3, 3] {
        return Err(format!("next press compared or visited {scanned:?} rows"));
    }
    Ok(())
}

#[test]
fn generated_row_comparison_refuses_stale_rows_and_excess_work() {
    for (point, expected) in [
        ("skip written row", "published scene differs"),
        ("visit every row", "retained visits exceed one"),
    ] {
        let error = rows::row_case(rows::RowEdit::Local, 8, 4, 2, |r| {
            r.seed_instance(seed(point));
        })
        .unwrap_err();
        eprintln!("row product seed {point}: {error}");
        assert_eq!(error, expected);
    }
}
