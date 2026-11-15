//! Executed assignments retain their identity through branches and inlined calls.
#![cfg(debug_assertions)]
use exact_kernel::Kernel;
use exact_runner::{DataError, DataSource, Runner, Value};
struct NoData;
impl DataSource for NoData {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}
#[test]
fn writes_join_the_executed_assignment_not_just_its_slot() {
    let dir = std::env::temp_dir().join(format!("exact-write-sites-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let app = dir.join("app.contract");
    let text = "component App\n  state n = 0\n  action inner\n    n = 2\n  action change(v: bool)\n    n = 1\n    if v\n      inner()\n    else\n      n = 3\n  view\n    text `${n}`\n";
    std::fs::write(&app, text).unwrap();
    let (plan, map) = contract::compile_path_mapped(&app).unwrap();
    let mut runner = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
    .observing_assignments();
    for (v, expected) in [(true, ["n = 1", "n = 2"]), (false, ["n = 1", "n = 3"])] {
        runner.act("change", vec![Value::Bool(v)]).unwrap();
        let seen: Vec<_> = runner
            .take_assignment_writes()
            .iter()
            .map(|(pc, _, _)| {
                let (_, (span, end)) = map.write(*pc).unwrap();
                let line = text.lines().nth(span.line as usize - 1).unwrap();
                line[span.col as usize - 1..end.end_col as usize - 1].to_string()
            })
            .collect();
        assert_eq!(seen, expected);
        assert!(runner.take_assignment_writes().is_empty());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pooled_bodies_keep_distinct_assignment_identities() {
    let dir = std::env::temp_dir().join(format!("exact-pooled-write-sites-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let app = dir.join("app.contract");
    std::fs::write(&app, "component App\n  state n = 0\n  action first\n    n = 1\n  action second\n    n = 1\n  view\n    text `${n}`\n").unwrap();
    let (plan, map) = contract::compile_path_mapped(&app).unwrap();
    assert_eq!(plan.actions[0].body, plan.actions[1].body);
    let mut ordinary = Runner::boot(
        plan.clone(),
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    ordinary.act("first", vec![]).unwrap();
    assert!(ordinary.take_assignment_writes().is_empty());
    let mut runner = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
    .observing_assignments();
    runner.act("first", vec![]).unwrap();
    let first = runner.take_assignment_writes()[0].0;
    runner.act("second", vec![]).unwrap();
    let second = runner.take_assignment_writes()[0].0;
    assert_ne!(
        first, second,
        "code pooling must not pool assignment identity"
    );
    assert_ne!(map.write(first).unwrap().1, map.write(second).unwrap().1);
    std::fs::remove_dir_all(dir).unwrap();
}
