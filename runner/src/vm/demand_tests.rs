use super::*;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::time::Instant;

const AWAITED: &[&str] = &[
    "edit-count-4",
    "edit-count-64",
    "hidden-reader-trap",
    "unread-derive-at-boot",
    "unread-root-on-two",
    "unread-inverse-on-zero",
    "unread-odd-after-refused-timer",
];

fn check_awaited(failed: &BTreeSet<&str>, awaited: &[&str]) -> Result<(), String> {
    let expected: BTreeSet<_> = awaited.iter().copied().collect();
    assert_eq!(expected.len(), awaited.len(), "duplicate awaited case");
    if failed == &expected {
        return Ok(());
    }
    Err(format!(
        "unlisted failures: {:?}\nlisted but passing: {:?}",
        failed.difference(&expected).collect::<Vec<_>>(),
        expected.difference(failed).collect::<Vec<_>>(),
    ))
}

#[test]
fn awaited_set_rejects_an_unlisted_failure_and_a_listed_pass() {
    let failed = BTreeSet::from(["failed"]);
    let error = check_awaited(&failed, &["passed"]).unwrap_err();
    assert_eq!(
        error,
        "unlisted failures: [\"failed\"]\nlisted but passing: [\"passed\"]",
    );
}

fn fixture(source: &str) -> Result<Runner<Data>, RunnerError> {
    Runner::boot(
        contract::compile(source).unwrap(),
        Data::new(records(1)),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
}

fn view(runner: &Runner<Data>, id: &str) -> Option<exact_kernel::ViewId> {
    let key = runner.kernel.find_first_by_test_id(id)?;
    Some(runner.kernel.node_by_key(key).unwrap().id)
}

fn text<'a>(runner: &'a Runner<Data>, id: &str) -> &'a str {
    runner
        .kernel
        .node(view(runner, id).unwrap())
        .unwrap()
        .props
        .str(exact_kernel::PropId::Text)
        .unwrap()
}

fn press(runner: &mut Runner<Data>, id: &str) -> Result<exact_kernel::CommitReceipt, RunnerError> {
    runner.dispatch(view(runner, id).unwrap(), crate::Event::Press)
}

fn number(runner: &Runner<Data>, name: &str, expected: f64) {
    assert_eq!(runner.slot(name), Some(&Value::Number(expected)), "{name}");
}

fn finite(error: RunnerError, name: &str) {
    assert!(
        matches!(&error, RunnerError::NonFiniteValue { name: actual } if actual == name),
        "expected a non-finite value for {name}, got {error:?}"
    );
}

fn range_trap(error: &RunnerError) {
    use crate::instance::InstanceError;
    use crate::vm::Trap;

    match error {
        RunnerError::Evaluation { error, .. } => range_trap(error),
        RunnerError::Trap(Trap::RangeCount { .. })
        | RunnerError::Instance(
            InstanceError::Evaluation {
                trap: Trap::RangeCount { .. },
                ..
            }
            | InstanceError::Trap(Trap::RangeCount { .. }),
        ) => {}
        error => panic!("expected the range count trap, got {error:?}"),
    }
}

// One input dirties K derives and reads just d0. Its total body work is at
// most one evaluation, across all turns and publication attempts.
fn edit_count(k: usize) -> bool {
    let mut source = String::from("component App\n  state input = 0\n");
    for i in 0..k {
        writeln!(source, "  derive d{i} = input + {i}").unwrap();
    }
    source += "  action edit\n    input = input + 1\n  view\n    text `${d0}` testId=\"value\"\n";
    let mut runner = fixture(&source).unwrap();
    assert_eq!(text(&runner, "value"), "0");
    let epoch = runner.kernel.epoch();
    let start = Instant::now();
    runner.act("edit", vec![]).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(text(&runner, "value"), "1");
    assert_eq!(runner.kernel.epoch(), epoch + 1);
    let evaluations = runner.derives_evaluated;
    eprintln!("K={k} evaluated={evaluations} bound=1 elapsed={elapsed:?}");
    assert!(evaluations > 0, "the changed displayed derive must run");
    evaluations <= 1
}

fn hidden_reader_trap() -> bool {
    let mut runner = fixture(
        r#"component App
  state divisor = 1
  state visible = false
  state result = 0
  derive risky = range(1 / divisor).length
  action set(value: number)
    divisor = value
  action show
    visible = true
  action hideAndTrap
    visible = false
    divisor = 0
  action read
    result = risky
  view
    column
      text `${divisor}:${result}` testId="value"
      if visible
        text `${risky}` testId="risky"
"#,
    )
    .unwrap();
    assert_eq!(text(&runner, "value"), "1:0");
    let before = runner.kernel.export(None).unwrap();
    if let Err(error) = runner.act("set", vec![Value::Number(0.0)]) {
        range_trap(&error);
        eprintln!("hidden-reader-trap: {error:?}");
        assert_eq!(runner.kernel.export(None).unwrap(), before);
        assert!(view(&runner, "risky").is_none());
        number(&runner, "divisor", 1.0);
        return false;
    }
    assert_eq!(text(&runner, "value"), "0:0");
    let before = runner.kernel.export(None).unwrap();
    for action in ["show", "read"] {
        let error = runner.act(action, vec![]).unwrap_err();
        range_trap(&error);
        assert_eq!(runner.kernel.export(None).unwrap(), before, "{action}");
        assert_eq!(runner.slot("visible"), Some(&Value::Bool(false)));
        number(&runner, "result", 0.0);
    }
    runner.act("set", vec![Value::Number(1.0)]).unwrap();
    runner.act("read", vec![]).unwrap();
    runner.act("show", vec![]).unwrap();
    assert_eq!(text(&runner, "value"), "1:1");
    assert_eq!(text(&runner, "risky"), "1");
    runner.act("hideAndTrap", vec![]).unwrap();
    assert_eq!(text(&runner, "value"), "0:1");
    assert!(view(&runner, "risky").is_none());
    true
}

fn nonfinite_inspection_model(runner: &Runner<Data>, slot: &str, input: f64, derive: &str) {
    let view = runner.roots()[0];
    runner
        .read_at(view, |env| {
            let plan = env.plan;
            let mut slots = env.slots.to_vec();
            let index = plan
                .slots
                .iter()
                .position(|row| plan.str(row.name) == slot)
                .unwrap();
            slots[index] = Value::Number(input);
            let row = plan
                .derives
                .iter()
                .find(|row| plan.str(row.name) == derive)
                .unwrap();
            let env = crate::vm::Env {
                slots: &slots,
                ..*env
            };
            let value = crate::vm::eval(plan.code(row.body), &env, &[])
                .unwrap()
                .value;
            assert!(value.typed(plan, row.ty), "{derive}: {value:?}");
            assert!(!value.conforms(plan, row.ty), "{derive}: {value:?}");
        })
        .unwrap();
}

fn unread_derive_at_boot() -> bool {
    let mut runner = match fixture(include_str!(
        "../../../semantics/corpus/numbers/refuse-boot.contract"
    )) {
        Ok(runner) => runner,
        Err(error) => {
            finite(error, "bad");
            return false;
        }
    };
    assert_eq!(text(&runner, "n"), "0");
    press(&mut runner, "inc").unwrap();
    assert_eq!(text(&runner, "n"), "1");
    true
}

fn unread_root_on_two() -> bool {
    let mut runner = fixture(include_str!(
        "../../../semantics/corpus/numbers/refuse-derive.contract"
    ))
    .unwrap();
    nonfinite_inspection_model(&runner, "n", 2.0, "root");
    let two = match press(&mut runner, "two") {
        Ok(_) => {
            number(&runner, "n", 2.0);
            number(&runner, "hits", 1.0);
            assert_eq!(text(&runner, "inv"), "50");
            true
        }
        Err(error) => {
            finite(error, "root");
            number(&runner, "n", 4.0);
            number(&runner, "hits", 0.0);
            assert_eq!(runner.derive("root"), Some(&Value::Number(4.0)));
            assert_eq!(text(&runner, "inv"), "25");
            false
        }
    };
    let before = runner.kernel.export(None).unwrap();
    finite(press(&mut runner, "zero").unwrap_err(), "inverse");
    assert_eq!(runner.kernel.export(None).unwrap(), before);
    press(&mut runner, "five").unwrap();
    number(&runner, "n", 5.0);
    number(&runner, "hits", if two { 2.0 } else { 1.0 });
    assert_eq!(text(&runner, "inv"), "20");
    two
}

fn unread_inverse_on_zero() -> bool {
    let mut runner = fixture(include_str!(
        "../../../semantics/corpus/properties/value-refusals.contract"
    ))
    .unwrap();
    let before = runner.kernel.export(None).unwrap();
    for id in ["write", "argument"] {
        assert!(press(&mut runner, id).is_err(), "{id}");
        number(&runner, "n", 1.0);
        assert_eq!(runner.kernel.export(None).unwrap(), before, "{id}");
    }
    nonfinite_inspection_model(&runner, "d", 0.0, "inverse");
    match press(&mut runner, "derive") {
        Ok(_) => {
            number(&runner, "d", 0.0);
            true
        }
        Err(error) => {
            finite(error, "inverse");
            number(&runner, "d", 1.0);
            assert_eq!(runner.derive("inverse"), Some(&Value::Number(1.0)));
            assert_eq!(runner.kernel.export(None).unwrap(), before);
            false
        }
    }
}

fn unread_odd_after_refused_timer() -> bool {
    let mut runner = fixture(include_str!(
        "../../../semantics/corpus/timers/refused-fire-keeps-time.contract"
    ))
    .unwrap();
    let before = runner.kernel.export(None).unwrap();
    let firing = runner.advance_timed(100.0);
    assert!(firing.receipts.is_empty());
    finite(firing.error.expect("timer write refuses"), "n");
    number(&runner, "n", 1.0);
    assert_eq!(text(&runner, "shown"), "1");
    assert_eq!(runner.kernel.export(None).unwrap(), before);
    match press(&mut runner, "bump") {
        Ok(_) => {
            number(&runner, "n", 2.0);
            assert_eq!(text(&runner, "shown"), (runner.now_ms() + 2.0).to_string());
            true
        }
        Err(error) => {
            finite(error, "odd");
            number(&runner, "n", 1.0);
            assert_eq!(runner.kernel.export(None).unwrap(), before);
            false
        }
    }
}

#[test]
fn derive_cases_match_the_awaited_set() {
    let cases = [
        ("edit-count-4", edit_count(4)),
        ("edit-count-64", edit_count(64)),
        ("hidden-reader-trap", hidden_reader_trap()),
        ("unread-derive-at-boot", unread_derive_at_boot()),
        ("unread-root-on-two", unread_root_on_two()),
        ("unread-inverse-on-zero", unread_inverse_on_zero()),
        (
            "unread-odd-after-refused-timer",
            unread_odd_after_refused_timer(),
        ),
    ];
    let failed = cases
        .into_iter()
        .filter_map(|(case, holds)| (!holds).then_some(case))
        .collect();
    eprintln!("awaited derive cases: {failed:?}");
    check_awaited(&failed, AWAITED).unwrap_or_else(|error| panic!("{error}"));
}
