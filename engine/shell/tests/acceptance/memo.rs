use super::*;
use crate::Shell;
impl Memo {
    pub(crate) fn retention_comparisons(&self) -> usize {
        self.retained.get()
    }
    pub(crate) fn clone_counts(&self) -> [usize; 5] {
        let entries = self.entries.borrow();
        [
            entries.len(),
            entries.iter().map(|e| e.frames.len()).sum(),
            entries.iter().map(|e| e.direct.len()).sum(),
            entries.iter().map(|e| e.trace.len()).sum(),
            self.reads.borrow().len(),
        ]
    }
}

#[test]
fn pending_results_are_not_kept_and_hidden_status_reads_are_stale() {
    let source =
        exact_explore_runner::differential::status_program("not pending(count)", false, false);
    let shell = Shell::with_sources(
        contract::compile(&source).unwrap(),
        1,
        Box::new(|_, _| unreachable!()),
    )
    .unwrap();
    let mut state = shell.state;
    let quiet = shell
        .plan
        .derives
        .iter()
        .position(|r| shell.plan.str(r.name) == "quiet")
        .unwrap() as u32;
    state.settling = Some(vec![false; shell.plan.resources.len()]);
    let pending = |memo: &Memo| {
        memo.entries
            .borrow()
            .iter()
            .any(|e| matches!(e.result, Err(Trap::Pending { .. })))
    };
    state.with_env(&shell.plan, &shell.strings, None, |env| {
        let entry = state.memo.pull(quiet, &env, 0).unwrap();
        assert!(matches!(entry.result, Err(Trap::Pending { .. })));
        assert!(!pending(&state.memo));
        // Retaining the refused intermediate result fails the same cache comparison.
        state.memo.entries.borrow_mut().push(entry);
        assert!(pending(&state.memo));
        state.memo.clear();
    });
    state.settling = None;
    state.with_env(&shell.plan, &shell.strings, None, |env| {
        assert_eq!(
            state.memo.pull(quiet, &env, 0).unwrap().result,
            Ok(Value::Bool(true))
        );
    });
    state.settling = Some(vec![false; shell.plan.resources.len()]);
    state.with_env(&shell.plan, &shell.strings, None, |env| {
        assert!(matches!(
            state.memo.pull(quiet, &env, 0).unwrap().result,
            Err(Trap::Pending { .. })
        ));
    });
    // Exposing an unsettled resource reuses the old true result and fails that comparison.
    state.expose_unsettled = true;
    state.with_env(&shell.plan, &shell.strings, None, |env| {
        assert_eq!(
            state.memo.pull(quiet, &env, 0).unwrap().result,
            Ok(Value::Bool(true))
        );
    });
}

pub(super) fn trace_seed(memo: &Memo, mut entry: Entry) -> Entry {
    if memo.lose_pending_trace && matches!(entry.result, Err(Trap::Pending { .. })) {
        entry.trace.clear();
    }
    entry
}

#[test]
fn memo_distinguishes_signed_zero_and_retains_single_nan_frame_entry() {
    use exact_plan::{asm::Asm, builder::PlanBuilder, RegionKind, TypeKind};
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let number = b.primitive(TypeKind::Number);
    let boolean = b.primitive(TypeKind::Bool);
    let empty = b.code(Asm::new());
    let (region, arms) = b.region(RegionKind::Each, None, None, 0, empty, empty, 1);
    let arm = arms[0];
    // Derive 0: reads item from frame 0, computes (1.0 / item) > 0.0 to distinguish +0.0 vs -0.0.
    let mut item_sign = Asm::new();
    item_sign
        .number(1.0)
        .load_item(0)
        .simple(Opcode::Div)
        .number(0.0)
        .simple(Opcode::Gt);
    let item_sign_code = b.code(item_sign);
    let item_derive = b.derive("item_sign", boolean, item_sign_code);
    b.set_derive_unsettled(item_derive, Some(arm));
    // Derive 1: reads bound from frame 0 and returns it directly (tests NaN frame identity).
    let mut bound_id = Asm::new();
    bound_id.load_bound(0);
    let bound_code = b.code(bound_id);
    let bound_derive = b.derive("bound_id", number, bound_code);
    b.set_derive_unsettled(bound_derive, Some(arm));
    let plan = b.finish().unwrap();
    let strings = vm::intern(&plan);
    let memo = Memo::default();

    let pull = |derive_idx: u32, frames: &[Frame]| {
        memo.begin();
        let env = Env {
            demand: Some(&memo),
            plan: &plan,
            strings: &strings,
            router: None,
            lists: None,
            format: None,
            geometry: None,
            slots: &[],
            derives: &[],
            resources: (&[]).into(),
            params: &[],
            frames,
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
        memo.pull(derive_idx, &env, 0).unwrap().result.unwrap()
    };

    let pos_frame = [Frame {
        key: Some(Box::new(Value::Number(0.0))),
        item: Some(Value::Number(0.0)),
        region: Some(region.0),
        ..Frame::default()
    }];
    let neg_frame = [Frame {
        key: Some(Box::new(Value::Number(-0.0))),
        item: Some(Value::Number(-0.0)),
        region: Some(region.0),
        ..Frame::default()
    }];
    assert_eq!(pull(item_derive.0, &pos_frame), Value::Bool(true));
    assert_eq!(memo.evaluated(), vec![item_derive.0]);
    assert_eq!(pull(item_derive.0, &neg_frame), Value::Bool(false));
    assert_eq!(memo.evaluated(), vec![item_derive.0]);
    // Pulling each again hits its separate cached entry without re-evaluating.
    assert_eq!(pull(item_derive.0, &pos_frame), Value::Bool(true));
    assert!(memo.evaluated().is_empty());
    assert_eq!(pull(item_derive.0, &neg_frame), Value::Bool(false));
    assert!(memo.evaluated().is_empty());
    assert_eq!(memo.entries.borrow().len(), 2);

    // Frame holding NaN in bound and row slots hits the cache and does not duplicate entries,
    // both with the same Rc and with a distinct equivalent RowSlots allocation.
    let make_nan_frame = || {
        let mut row_map = BTreeMap::new();
        row_map.insert(0, Value::Number(f64::NAN));
        [Frame {
            bound: Some(Value::Number(f64::NAN)),
            region: Some(region.0),
            row: Some(Rc::new(RefCell::new(row_map))),
            ..Frame::default()
        }]
    };
    let nan_frame = make_nan_frame();
    let first = pull(bound_derive.0, &nan_frame);
    assert!(matches!(first, Value::Number(n) if n.is_nan()));
    assert_eq!(memo.evaluated(), vec![bound_derive.0]);
    assert_eq!(memo.entries.borrow().len(), 3);

    let second = pull(bound_derive.0, &nan_frame);
    assert!(matches!(second, Value::Number(n) if n.is_nan()));
    assert!(memo.evaluated().is_empty(), "NaN frame must hit cache");
    assert_eq!(
        memo.entries.borrow().len(),
        3,
        "NaN frame must not accumulate duplicate cache entries"
    );

    let nan_frame_distinct_rc = make_nan_frame();
    let third = pull(bound_derive.0, &nan_frame_distinct_rc);
    assert!(matches!(third, Value::Number(n) if n.is_nan()));
    assert!(
        memo.evaluated().is_empty(),
        "equivalent distinct RowSlots with NaN must hit cache"
    );
    assert_eq!(memo.entries.borrow().len(), 3);
}
