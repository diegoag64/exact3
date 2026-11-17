use super::*;
fn fixture(source: &str) -> exact_plan::Plan {
    contract::compile(source).unwrap()
}
#[test]
fn leaf_updates_require_direct_leaf_reads_and_refuse_every_missing_hook() {
    let compiled = fixture(include_str!(
        "../../apps/web-fixture/turn-shop/app.contract"
    ));
    let plan = Plan::new(&compiled);
    plan.facts.binding_graph.set(true);
    assert_eq!(slots(&plan).len(), 1);
    assert!(enabled(&plan));
    let source = include_str!("mutation.js");
    assert!(turn(&plan, source.into()).is_ok());
    for seed in [String::new(), "/*turn.validate*/prepared=view();".repeat(2)] {
        assert!(turn(
            &plan,
            source.replace("/*turn.validate*/prepared=view();", &seed)
        )
        .is_err());
    }
    let source = format!(
        "const bindingCache=new Map(),regionCache=new Map();{}",
        HOOKS
            .iter()
            .map(|(from, _)| *from)
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(wire(&plan, source.clone()).is_ok());
    for from in HOOKS
        .iter()
        .map(|(from, _)| *from)
        .chain(["const bindingCache=new Map(),regionCache=new Map();"])
    {
        for to in [String::new(), from.repeat(2)] {
            assert!(wire(&plan, source.replace(from, &to)).is_err(), "{from}");
        }
    }
    for expression in ["quantity.trim()", "quantity + \"x\""] {
        let source = include_str!("../../apps/web-fixture/turn-shop/app.contract").replace(
            "text quantity testId=",
            &format!("text ({expression}) testId="),
        );
        let compiled = fixture(&source);
        let plan = Plan::new(&compiled);
        plan.facts.binding_graph.set(true);
        assert!(!enabled(&plan), "{expression}");
        assert_eq!(wire(&plan, "unselected".into()).unwrap(), "unselected");
    }
}

#[test]
fn leaf_work_counts_every_iteration_and_refuses_missing_hooks() {
    let source = include_str!("leaf-updates.js");
    assert!(instrument(source).is_ok());
    for from in WORK {
        for to in [String::new(), from.repeat(2)] {
            assert!(instrument(&source.replace(from, &to)).is_err(), "{from}");
        }
    }
}

#[test]
fn nonrepeated_scalar_readers_select_no_leaf_runtime() {
    let compiled = fixture(include_str!("../../apps/web-fixture/saves/app.contract"));
    let plan = Plan::new(&compiled);
    plan.facts.binding_graph.set(true);
    assert!(!enabled(&plan));
    assert_eq!(wire(&plan, "unselected".into()).unwrap(), "unselected");
}

#[test]
fn seeded_leaf_range_parent_requires_one_anchor() {
    let source = include_str!("leaf-updates.js");
    assert!(range_parent(source).is_ok());
    for replacement in [String::new(), "firstElementChild:node".repeat(2)] {
        assert!(range_parent(&source.replace("firstElementChild:node", &replacement)).is_err());
    }
}
