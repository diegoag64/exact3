//! The body every product shares: boot the plan named on the command line with the
//! product's generated links, run each action that takes no parameter, type into
//! the field named `a`, and print the published texts.
use exact_plan::{ActionsId, EventKind, Plan, Value};

pub fn run(links: exact_core_plan::Links) {
    let path = std::env::args_os()
        .nth(1)
        .expect("supply the compiled plan");
    let p = Plan::decode(&std::fs::read(path).unwrap()).unwrap();
    let mut session =
        exact_core_plan::boot_selected(&p, 1, Default::default(), "/", 0., links).unwrap();
    for (i, action) in p.actions.iter().enumerate() {
        if action.params.len == 0 {
            session.action(ActionsId(i as u32), &[]).unwrap();
        }
    }
    if let Some(field) = session.target("a") {
        session
            .dispatch(field, EventKind::Input, Some(Value::str("typed")))
            .unwrap();
    }
    let reader = session.reader();
    let mut at = 0;
    while let Some(node) = reader.node_at(at) {
        println!("{at}: {:?}", node.text);
        at += 1;
    }
}
