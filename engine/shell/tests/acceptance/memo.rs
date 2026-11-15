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
