//! The scene walk's one traversal answers, for every node, what `site_of` answers for it
//! alone: the plan site and every key and arm crossed.
use super::*;
use exact_runner::instance::InstanceStep;

type Sites = Vec<(exact_kernel::ViewId, exact_plan::NodesId, Vec<InstanceStep>)>;

/// Nodes compared, keyed nodes among them, and the nodes the two reads disagree on.
fn compare(engine: &Interim, all: Sites) -> (usize, usize, Vec<String>) {
    let runner = engine.runner.as_ref().unwrap();
    let mut one = std::collections::HashMap::new();
    for (view, site, steps) in all {
        one.entry(view).or_insert((site, steps));
    }
    let (mut compared, mut keyed, mut wrong) = (0, 0, vec![]);
    let kernel = runner.kernel();
    let mut stack = kernel.roots();
    while let Some(view) = stack.pop() {
        let Some(node) = kernel.node(view) else {
            continue;
        };
        stack.extend(node.children());
        let alone = runner.site_of(view);
        compared += alone.is_some() as usize;
        let rows = |s: &[InstanceStep]| s.iter().any(|s| matches!(s, InstanceStep::Row { .. }));
        keyed += alone.as_ref().is_some_and(|(_, s)| rows(s)) as usize;
        if alone != one.remove(&view) {
            wrong.push(format!("{view:?}"));
        }
    }
    (compared, keyed, wrong)
}

fn feed() -> Interim {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-fixture/feed");
    let mut engine = Interim::new(&app.join("app.contract"), 1).unwrap();
    engine.open("/").unwrap();
    let body = br#"[{"id":"a","title":"A"},{"id":"b","title":"B"},{"id":"c","title":"C"}]"#;
    for w in engine.take_work() {
        let reply = Reply::Response {
            status: 200,
            headers: vec![],
            body: body.to_vec(),
        };
        assert_eq!(engine.deliver(&w.capability, reply), Verdict::Accepted);
    }
    engine
}

fn notes() -> Interim {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
    let mut engine = Interim::new(&app.join("app.contract"), 1).unwrap();
    let report = exact_engine_slice::run(&mut engine, &app).unwrap();
    assert!(report.failures().is_empty(), "{:#?}", report.failures());
    engine
}

#[test]
fn one_traversal_answers_what_each_node_alone_does() {
    for (name, engine, floor) in [("feed", feed(), 3), ("notes", notes(), 2)] {
        let all = engine.runner.as_ref().unwrap().sites_all();
        let (compared, keyed, wrong) = compare(&engine, all);
        eprintln!(
            "{name}: {compared} nodes, {keyed} in rows, {} wrong",
            wrong.len()
        );
        assert!(wrong.is_empty(), "{name}: {wrong:?}");
        assert!(
            compared > floor && keyed >= floor,
            "{name}: {compared} {keyed}"
        );
    }
}

/// Seed: a traversal that loses the rows' keys is refused.
#[test]
fn seeded_traversal_without_row_keys_is_refused() {
    let engine = feed();
    let mut all = engine.runner.as_ref().unwrap().sites_all();
    for (_, _, steps) in &mut all {
        steps.retain(|s| !matches!(s, InstanceStep::Row { .. }));
    }
    let (_, keyed, wrong) = compare(&engine, all);
    assert!(keyed >= 3 && wrong.len() == keyed, "{keyed} {wrong:?}");
}
