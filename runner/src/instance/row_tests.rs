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
                .find_frames(
                    target,
                    |v| kernel.node(v).and_then(|n| n.parent),
                    &mut lookup,
                    &mut find::LookupProbe {
                        use_index: fault != Some("search attached rows"),
                        direct_first: true,
                        regions: 0,
                    },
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
fn attached_lookup_compares_one_row_at_every_position() {
    assert_eq!(attached_readings(None), [[1, 1, 1]; 2]);
    let scanned = attached_readings(Some("search attached rows"));
    assert_eq!(scanned, [[1, 6, 10], [1, 5001, 10000]]);
}

fn attached_readings(fault: Option<&'static str>) -> [[usize; 3]; 2] {
    let plan = contract::compile(PROGRAM).unwrap();
    [10, 10_000].map(|size| {
        [0, size / 2, size - 1]
            .map(|position| run(&plan, size, position, Change::Local, fault).unwrap())
    })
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

#[test]
fn collection_comparison_refuses_an_unscoped_row_write() {
    let why = rows::row_case(rows::RowEdit::TwoOwners, 3, 0, 1, |r| {
        r.set_full_evaluation(true);
        r.seed_instance(seed("ignore collection write scope"));
    })
    .unwrap_err();
    eprintln!("unscoped write: {why}");
    assert_eq!(why, "untouched collection refused its captured measurement");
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
fn equal_enclosing_row_writes_leave_dependents_untouched() {
    assert_eq!(equal_write_scans(None), [1, 1]);
    assert_eq!(equal_write_scans(Some("keep equal write")), [12, 10_002]);
}

fn equal_write_scans(fault: Option<&'static str>) -> [usize; 2] {
    [10, 10_000].map(|size| {
        let mut r = boot(
            &NESTED
                .replace("shared = shared + 1", "shared = shared")
                .replace("[0, 1, 2] key=b", &format!("range({size}) key=b")),
        );
        if let Some(point) = fault {
            r.seed_instance(seed(point));
        }
        let before = r.kernel().export(None).unwrap();
        let start = Instant::now();
        tap(&mut r, "outer-0");
        let elapsed = start.elapsed();
        assert_eq!(r.kernel().export(None).unwrap(), before);
        let scans = r.last_instance_work().rows_scanned;
        eprintln!("size={size} equal write scans={scans} elapsed={elapsed:?}");
        scans
    })
}

#[test]
fn a_collection_commit_compares_only_its_owning_row() {
    assert_eq!(collection_commit_counts(None), [1, 1]);
    assert_eq!(
        collection_commit_counts(Some("scan journal rows")),
        [10, 10_000]
    );
}

fn collection_commit_counts(fault: Option<&'static str>) -> [usize; 2] {
    [10, 10_000].map(|size| {
        let mut r = boot(&format!(
            r#"component App
  view
    column
      for item in range({size}) key=item
        Counter(item=item)
component Counter
  props
    item: number
  state count = 0
  action increment
    count = count + 1
  view
    column
      button press=increment testId=`row-${{item}}`
        text `${{count}}`
      if item == {size} - 1
        list virtualized=true height=40
          for entry in [0] key=entry
            text `${{count}}` testId="last-value"
"#,
        ));
        if let Some(point) = fault {
            r.seed_instance(seed(point));
        }
        let target = view(&r, &format!("row-{}", size - 1));
        let start = Instant::now();
        r.dispatch(target, crate::Event::Press).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(text(&r, "last-value"), "1");
        let compared = r.last_instance_work().journal_rows_compared;
        eprintln!("size={size} commit row comparisons={compared} elapsed={elapsed:?}");
        compared
    })
}

#[test]
fn keyed_reorder_keeps_state_and_addresses_the_new_position() {
    moved_press();
}

#[test]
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
    assert_eq!(detached_update_scans(None), [1, 1]);
    assert_eq!(detached_update_scans(Some("scan moved rows")), [11, 10_001]);
}

fn detached_update_scans(fault: Option<&'static str>) -> [usize; 2] {
    [10, 10_000].map(|size| {
        let mut r = boot(&format!(
            r#"component App
  state items = range({size})
  state shown = true
  action move
    items = range({size}).map(i => i == {size} - 1 ? 0 : i + 1)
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
      text `${{count}}` testId=`count-${{item}}`
      if shown
        column focusout=leave testId=`wrap-${{item}}`
          input aria-label="Field" blur=move testId=`field-${{item}}`
"#,
        ));
        let wrapper = view(&r, "wrap-0");
        r.dispatch(view(&r, "field-0"), crate::Event::Blur).unwrap();
        assert!(r.kernel().node(wrapper).is_none());
        if let Some(point) = fault {
            r.seed_instance(seed(point));
        }
        let start = Instant::now();
        r.dispatch(
            wrapper,
            crate::Event::Focusout {
                target: "field-0".into(),
                related_target: None,
            },
        )
        .unwrap();
        let elapsed = start.elapsed();
        assert_eq!(text(&r, "count-0"), "1");
        assert_eq!(text(&r, "count-1"), "0");
        let scans = r.last_instance_work().rows_scanned;
        eprintln!("size={size} detached update scans={scans} elapsed={elapsed:?}");
        scans
    })
}

#[test]
fn an_attached_press_does_not_search_a_sibling_list_instance() {
    assert_eq!(sibling_searches(None), [0, 0]);
    assert_eq!(sibling_searches(Some("search sibling list")), [1, 7]);
}

fn sibling_searches(seed: Option<&'static str>) -> [usize; 2] {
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
        let missed = r.last_instance_work().row_scope_misses;
        eprintln!("groups={groups} rows={rows} sibling probes={missed} elapsed={elapsed:?}");
        missed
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
        ("keep refused writes", "refusal left unpublished row writes"),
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
        if r.has_unpublished_row_writes() {
            return Err("refusal left unpublished row writes".into());
        }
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
    if scanned != [2, 2] {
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

fn tail_index_readings(fault: Option<&'static str>) -> [[(usize, usize); 2]; 3] {
    [10, 1_000, 10_000].map(|size| {
        let mut r = boot(&format!(
            r#"component App
  state size = {size}
  action append
    size = size + 1
  action remove
    size = size - 1
  view
    column
      button "Append" press=append testId="append"
      button "Remove" press=remove testId="remove"
      for item, i in range(size) key=i
        button press=remove testId=`row-${{item}}`
          text `${{item}}`
"#
        ));
        if let Some(point) = fault {
            r.seed_instance(seed(point));
        }
        let first = view(&r, "row-0");
        let previous_tail = view(&r, &format!("row-{}", size - 1));
        let added = format!("row-{size}");
        ["append", "remove"].map(|press| {
            let start = Instant::now();
            tap(&mut r, press);
            let work = r.last_instance_work();
            let mounted = r.kernel().find_first_by_test_id(&added).is_some();
            assert_eq!(mounted, press == "append");
            assert_eq!(view(&r, "row-0"), first);
            assert_eq!(view(&r, &format!("row-{}", size - 1)), previous_tail);
            eprintln!(
                "size={size} press={press} entries={} comparisons={} elapsed={:?}",
                work.row_index_entries,
                work.row_index_comparisons,
                start.elapsed()
            );
            (work.row_index_entries, work.row_index_comparisons)
        })
    })
}

fn check_tail_index(fault: Option<&'static str>) -> Result<(), [[(usize, usize); 2]; 3]> {
    let readings = tail_index_readings(fault);
    if readings == [[(0, 0); 2]; 3] {
        Ok(())
    } else {
        Err(readings)
    }
}

#[test]
fn positional_tail_changes_do_no_index_work_for_retained_rows() {
    check_tail_index(None).unwrap();
    let rejected = check_tail_index(Some("rebuild the tail index")).unwrap_err();
    assert!(rejected.into_iter().all(|edits| edits
        .into_iter()
        .all(|(entries, comparisons)| entries > 0 && comparisons > 0)));
}

#[test]
fn list_free_press_skips_an_unrelated_active_arm() {
    fn readings(direct_first: bool) -> Result<(), usize> {
        let mut r = boot(
            r#"component App
  state active = true
  state count = 0
  action increment
    count = count + 1
  view
    column
      if active
        if active
          text "Unrelated"
      button press=increment testId="direct"
        text `${count}` testId="count"
"#,
        );
        let target = view(&r, "direct");
        let mut probe = find::LookupProbe {
            use_index: true,
            direct_first,
            regions: 0,
        };
        r.instance_for_test()
            .find_frames(
                target,
                |v| r.kernel().node(v).and_then(|n| n.parent),
                &mut 0,
                &mut probe,
            )
            .unwrap();
        tap(&mut r, "direct");
        assert_eq!(text(&r, "count"), "1");
        if probe.regions == 0 {
            Ok(())
        } else {
            Err(probe.regions)
        }
    }
    assert_eq!(readings(true), Ok(()));
    assert_eq!(readings(false), Err(2));
}

fn measurement(
    r: &Runner,
    list: &str,
    width: f64,
    pin: Option<ViewId>,
) -> crate::CollectionFeedback {
    let c = r.collection(view(r, list)).unwrap();
    assert!(!c.rows.is_empty());
    crate::CollectionFeedback {
        view: c.view,
        revision: c.revision,
        scroll_sequence: c.scroll_sequence + 1,
        offset: 0.0,
        port_main: 100.0,
        port_cross: width,
        cross: width,
        padding: [0.0; 2],
        focus_view: None,
        interaction_view: pin,
        measurements: c
            .rows
            .iter()
            .map(|row| crate::RowMeasurement {
                view: row.view,
                epoch: row.epoch,
                size: 20.0,
            })
            .collect(),
    }
}

#[test]
fn an_equal_row_write_ends_the_reorder_preview() {
    assert_eq!(equal_write_preview(None), Ok(()));
    assert_eq!(
        equal_write_preview(Some("drop equal list write")),
        Err("equal write left the preview active")
    );
}

fn equal_write_preview(fault: Option<&'static str>) -> Result<(), &'static str> {
    let mut r = boot(
        r#"component App
  view
    column
      for item in [0] key=item
        Outer()
component Outer
  state values = [1]
  action write
    values = [1]
  action move(item: string, before: option<string>)
    values = [2]
  view
    column
      button "Write" press=write testId="write"
      list id="arrange" testId="list" virtualized=true estimated-item-height=20 height=100 reorderdrop=move
        for key in ["a", "b"] key=key
          column reorderFor="arrange" testId=`grip-${key}` height=20
            text `${values.length}`
"#,
    );
    let handle = r.kernel().find_first_by_test_id("grip-a").unwrap();
    let pin = Some(r.kernel().node_by_key(handle).unwrap().id);
    for _ in 0..3 {
        let feedback = measurement(&r, "list", 320.0, pin);
        r.collection_feedback(feedback).unwrap();
    }
    let binding = r.reorder_binding(handle).unwrap();
    let geometry = r.reorder_geometry(binding.list).unwrap();
    let token = r.begin_reorder(binding, geometry).unwrap().unwrap().token;
    let geometry = r.reorder_geometry(binding.list).unwrap();
    r.preview_reorder(token, geometry, 39.0).unwrap();
    let preview = r.reorder_frame(token).unwrap();
    assert!(!preview.terminal && preview.wrappers.iter().any(|row| row.offset != 0.0));
    if let Some(point) = fault {
        r.seed_instance(seed(point));
    }
    tap(&mut r, "write");
    let preview = r.reorder_frame(token).unwrap();
    if !preview.terminal || preview.wrappers.iter().any(|row| row.offset != 0.0) {
        return Err("equal write left the preview active");
    }
    Ok(())
}

#[test]
fn a_sibling_list_refuses_feedback_for_its_old_width() {
    assert_eq!(sibling_width_feedback(None), Ok(()));
    assert_eq!(
        sibling_width_feedback(Some("ignore list width change")),
        Err("old-width feedback was accepted")
    );
}

fn sibling_width_feedback(fault: Option<&'static str>) -> Result<(), &'static str> {
    let mut r = boot(
        r#"component App
  view
    column
      for item in [0] key=item
        Outer()
component Outer
  state width = 320
  action narrow
    width = 120
  view
    column
      for side in [0, 1] key=side
        Inner(side=side, width=width, narrow=narrow)
component Inner
  props
    side: number
    width: number
    narrow: action
  state count = 0
  action press
    count = count + 1
    narrow()
  view
    column
      button "Narrow" press=press testId=`press-${side}`
      list virtualized=true width=width height=100 estimated-item-height=20 testId=`list-${side}`
        for item in [0] key=item
          text `Wrapping text for the width measurement: ${count}`
"#,
    );
    let list = view(&r, "list-1");
    let root = r.roots()[0];
    let layout = |r: &mut Runner| {
        r.kernel_mut()
            .compute_layout(root, exact_kernel::Offer::definite(400.0, 400.0))
            .unwrap();
        r.kernel().node(list).unwrap().frame.width
    };
    assert_eq!(layout(&mut r), 320.0);
    let before = measurement(&r, "list-1", 320.0, None);
    r.collection_feedback(before).unwrap();
    let mut queued = measurement(&r, "list-1", 320.0, None);
    queued.measurements[0].size = 99.0;
    if let Some(point) = fault {
        r.seed_instance(seed(point));
    }
    tap(&mut r, "press-0");
    assert_eq!(layout(&mut r), 120.0);
    let before = r.collection(list).unwrap();
    r.collection_feedback(queued).unwrap();
    if r.collection(list).unwrap() != before {
        return Err("old-width feedback was accepted");
    }
    let resize = measurement(&r, "list-1", 120.0, None);
    r.collection_feedback(resize).unwrap();
    let mut fresh = measurement(&r, "list-1", 120.0, None);
    fresh.measurements[0].size = 35.0;
    r.collection_feedback(fresh).unwrap();
    assert_eq!(r.collection(list).unwrap().rows[0].size, 35.0);
    Ok(())
}

#[test]
fn positional_tail_after_kept_roots_change_keeps_both_lookup_paths() {
    let mut r = boot(
        r#"component App
  state size = 1
  state alternate = false
  action append
    size = size + 1
  action remove
    size = size - 1
  action switch
    alternate = true
  view
    column
      button "Append" press=append testId="append"
      button "Remove" press=remove testId="remove"
      button "Switch" press=switch testId="switch"
      for item, i in range(size) key=i
        Cell(item=item, alternate=alternate)
component Cell
  props
    item: number
    alternate: bool
  state count = 0
  action increment
    count = count + 1
  view
    if alternate
      button press=increment testId=`live-${item}`
        text `${count}` testId=`count-${item}`
    else
      text "Before"
"#,
    );
    tap(&mut r, "switch");
    tap(&mut r, "append");
    for (id, expected) in [("0", "1"), ("1", "1"), ("0", "2")] {
        tap(&mut r, &format!("live-{id}"));
        assert_eq!(text(&r, &format!("count-{id}")), expected);
        assert_eq!(r.last_instance_work().rows_scanned, 2);
    }

    let before = r.kernel().export(None).unwrap();
    let fault = seed("handoff");
    r.seed_instance(fault.clone());
    for edit in ["append", "remove"] {
        assert!(r.dispatch(view(&r, edit), crate::Event::Press).is_err());
        assert_eq!(r.kernel().export(None).unwrap(), before);
    }
    assert_eq!(fault.borrow().hits, 2);
    fault.borrow_mut().skip = usize::MAX;

    tap(&mut r, "live-1");
    assert_eq!(text(&r, "count-1"), "2");
    tap(&mut r, "remove");
    tap(&mut r, "append");
    tap(&mut r, "live-1");
    assert_eq!(text(&r, "count-1"), "1");
    assert_eq!(text(&r, "count-0"), "2");
}
