use super::*;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use exact_engine_cost::{law, measured};
fn baseline(n: usize, refused: bool) -> u64 {
    include_str!("baseline.tsv")
        .lines()
        .filter_map(|l| {
            let c = l.split('\t').collect::<Vec<_>>();
            (c.len() == 6
                && c[0] == "host-dev"
                && c[1] == n.to_string()
                && c[2] == refused.to_string())
            .then(|| c[5].parse().unwrap())
        })
        .next()
        .expect("baseline contains every measured cell")
}
fn ceiling(base: u64, refused: bool) -> u64 {
    base + (if refused { base } else { base / 5 }).max(17_448)
}
fn compare(total: u64, n: usize, refused: bool) -> Result<(), String> {
    let limit = ceiling(baseline(n, refused), refused);
    exact_engine_cost::ceiling(total, limit)
        .and_then(|_| {
            law(
                total as f64 / baseline(n, refused) as f64,
                limit as f64 / baseline(n, refused) as f64,
                None,
            )
        })
        .map_err(|e| format!("N={n} refused={refused}: {e}"))
}
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn sample(plan: &Plan, refused: bool, rebuild: bool) -> (u64, u64) {
    let mut r = boot(plan, false);
    let key = r.kernel.find_first_by_test_id("row-0").unwrap();
    let view = r.kernel.node_by_key(key).unwrap().id;
    let (_, frames) = r
        .tree
        .as_ref()
        .unwrap()
        .find(view, |v| r.kernel.node(v).and_then(|n| n.parent), &mut 0)
        .unwrap();
    let row = frames
        .iter()
        .rev()
        .find_map(|f| f.row.as_ref())
        .unwrap()
        .clone();
    let slot = *row.borrow().keys().next().unwrap();
    let value = Value::Number(if refused { 0.0 } else { 2.0 });
    let old = row.borrow_mut().insert(slot, value);
    r.row_writes.record(&frames, &row, slot);
    let mut turn = crate::instance::Turn::default(); // as a checkpoint opens it
    turn.slot(row.clone(), slot, old);
    r.turn = std::env::var_os("EXACT_TXN_UNRECORDED")
        .is_none()
        .then_some(turn);
    let mut tree = 0;
    let ops = r.update_ops(true, |tree_, u| {
        let (result, cost) = measured(|| {
            // The seed rebuilds through the same bracket and law.
            let candidate = rebuild.then(|| boot(plan, false));
            let result = tree_.update(u);
            let _ = result
                .is_err()
                .then(|| u.turn.as_mut().map(|t| tree_.undo(t)));
            std::hint::black_box(candidate);
            result
        });
        tree = cost.instructions;
        result
    });
    let mut apply = 0;
    match ops {
        Ok((ops, _, _)) => {
            assert!(!refused);
            let (turn, tree) = (r.turn.as_mut(), r.tree.as_mut().unwrap());
            let commit = |t| tree.commit(t);
            let (result, cost) =
                measured(|| (r.kernel.apply(0, r.batch + 1, &ops), turn.map(commit)).0);
            apply = cost.instructions;
            result.unwrap();
            assert_eq!(
                r.kernel
                    .node(view)
                    .unwrap()
                    .props
                    .str(exact_kernel::PropId::Text),
                Some("0.5")
            );
            assert_eq!(ops.len(), 1);
        }
        Err(e) => assert!(refused && format!("{e:?}").contains("RangeCount"), "{e:?}"),
    }
    (tree, apply)
}
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "release instruction law; hourly, alone"]
fn instruction_baselines() {
    assert!(
        !std::hint::black_box(cfg!(debug_assertions)),
        "run --release"
    );
    let mut failures = Vec::new();
    for n in [10, 100, 1000, 10000] {
        let source = format!(
            r#"component App
  view
    column
      for i in range({n}) key=i
        Row(i=i)
component Row
  props
    i: number
  state value = 1
  view
    column
      text `${{(i + 1) / value}}` testId=`row-${{i}}`
      for probe in range(value == 0 ? 1 / value : 1) key=probe
        text "probe"
"#
        );
        let plan = contract::compile(&source).unwrap();
        for refused in [false, true] {
            let mut samples = Vec::new();
            for i in 0..32 {
                let (t, a) = sample(&plan, refused, false);
                if i >= 2 {
                    samples.push(t + a);
                }
            }
            samples.sort_unstable();
            let median = samples[samples.len() / 2];
            eprintln!(
                "cost: N={n} refused={refused} total={median} ceiling={}",
                ceiling(baseline(n, refused), refused)
            );
            if let Err(e) = compare(median, n, refused) {
                failures.push(e);
            }
            if n == 10 {
                let (t, a) = sample(&plan, refused, true);
                assert!(
                    compare(t + a, n, refused).is_err(),
                    "whole-rebuild seed escaped the same cost comparison"
                );
                eprintln!(
                    "rebuild seed refused={refused}: {} refused by {}",
                    t + a,
                    ceiling(baseline(n, refused), refused)
                );
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
fn helper_cost_comparison_refuses_growth() {
    for n in [10, 100, 1000, 10000] {
        for refused in [false, true] {
            let b = baseline(n, refused);
            assert!(compare(b, n, refused).is_ok());
            assert!(compare(ceiling(b, refused) + 1, n, refused).is_err());
        }
    }
}
