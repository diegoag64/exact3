use crate::{active::events::replace_once, expr::Scope, plan::Plan};
use exact_plan::{Code, Opcode, RegionKind, RegionsId, Stdlib};
use exact_runner::{machine::Instruction, vm::instructions};

fn field(plan: &Plan, code: Code, name: u64) -> Option<Instruction> {
    let mut ops = instructions(plan.code(code));
    let base = ops.next()?.ok()?;
    let field = ops.next()?.ok()?;
    let end = ops.next()?.ok()?;
    (field.op == Opcode::Field
        && field.args[0] == name
        && end.op == Opcode::Return
        && ops.next().is_none())
    .then_some(base)
}

// An entry row iterates the stack of a row from the declared router's tabs.
fn tab_stack(plan: &Plan, id: RegionsId) -> Option<()> {
    let stack = plan.region(id);
    let tab = field(plan, stack.subject, 1)?;
    let entry_key = field(plan, stack.key, 0)?;
    if stack.kind != RegionKind::Each
        || tab.op != Opcode::LoadItem
        || entry_key.op != Opcode::LoadItem
        || entry_key.args[0] != 0
    {
        return None;
    }
    let scope = Scope::at_arm(plan, stack.arm?);
    let tabs = plan.region(scope.frame_region(tab.args[0])?);
    let router = field(plan, tabs.subject, 1)?;
    let tab_key = field(plan, tabs.key, 0)?;
    (tabs.kind == RegionKind::Each
        && router.op == Opcode::LoadSlot
        && router.args[0] == u64::from(plan.router?.0)
        && tab_key.op == Opcode::LoadItem
        && tab_key.args[0] == 0)
        .then_some(())
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    *plan.facts.scroll_retention.get_or_init(|| {
        plan.facts.cold_region.is_none()
            && crate::routes::joined(plan)
            && !crate::regions::eligible(plan)
            && plan
                .routes
                .iter()
                .filter(|r| !r.notfound && r.parent.is_none())
                .count()
                > 1
            && !crate::routes::scroll_kinds(plan).is_empty()
            && (0..plan.regions.len()).any(|i| tab_stack(plan, RegionsId(i as u32)).is_some())
    })
}

pub(crate) fn frame(plan: &Plan, code: Code, scope: &Scope) -> Option<u64> {
    if !enabled(plan) {
        return None;
    }
    let ops = instructions(plan.code(code))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let [entry, id, stringify, end] = ops.as_slice() else {
        return None;
    };
    if entry.op != Opcode::LoadItem
        || id.op != Opcode::Field
        || id.args[0] != 0
        || stringify.op != Opcode::Call
        || stringify.args[0] != Stdlib::ToString as u64
        || end.op != Opcode::Return
    {
        return None;
    }
    let depth = entry.args[0];
    tab_stack(plan, scope.frame_region(depth)?)?;
    Some(depth + u64::from(scope.shift()))
}

const DOM_HOOKS: &[(&str, &str)] = &[
    ("if(!node._door){", "routeScrollAdd(node);"),
    (
        "node._press=row.press;",
        "if(row.scrollFrame!==undefined)routeScrollFrames.set(node,row.scrollFrame);",
    ),
    (
        "for(const node of old.values())node.remove();",
        "if(parent===r)routeScrollMounted();",
    ),
];

const RESTORE_HOOKS: &[(&str, &str)] = &[
    (
        "function routeScrollRestore(restore){",
        "function routeScrollRestore(restore){const selection=routeScrollSelection;routeScrollSelection=undefined;",
    ),
    (
        "for(const node of routeScrollers()){",
        "for(const node of selection&&!restore?routeScrollReset(selection):routeScrollers()){",
    ),
];

pub(crate) fn runtime(mut source: String) -> Result<String, String> {
    for (anchor, to) in RESTORE_HOOKS {
        source = replace_once(&source, anchor, to)?;
    }
    source.push_str(include_str!("route-retained-scroll.js"));
    Ok(source)
}

pub(crate) fn dom(mut source: String) -> Result<String, String> {
    for (anchor, after) in DOM_HOOKS {
        source = replace_once(&source, anchor, &format!("{anchor}{after}"))?;
    }
    let remove = DOM_HOOKS[2].0;
    replace_once(
        &source,
        remove,
        &format!("if(old.size)routeScrollDrop(old.values());{remove}"),
    )
}

#[test]
fn seeded_scroller_lifecycle_hooks_require_one_anchor() {
    let source = include_str!("mutation-dom.js");
    assert!(dom(source.into()).is_ok());
    for (anchor, _) in DOM_HOOKS {
        for seed in [String::new(), anchor.repeat(2)] {
            assert!(dom(source.replace(anchor, &seed))
                .unwrap_err()
                .contains(anchor));
        }
    }
}

#[test]
fn seeded_scroller_restore_hooks_require_one_anchor() {
    let source = RESTORE_HOOKS
        .iter()
        .map(|(anchor, _)| *anchor)
        .collect::<String>();
    assert!(runtime(source.clone()).is_ok());
    for (anchor, _) in RESTORE_HOOKS {
        for seed in [String::new(), anchor.repeat(2)] {
            assert!(runtime(source.replace(anchor, &seed))
                .unwrap_err()
                .contains(anchor));
        }
    }
}
