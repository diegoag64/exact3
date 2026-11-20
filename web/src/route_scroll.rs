use crate::{active::events::replace_once, expr::Scope, plan::Plan};
use exact_plan::{Code, Opcode, RegionKind, RegionsId, Stdlib};
use exact_runner::{machine::Instruction, vm::instructions};

fn projection(plan: &Plan, code: Code, op: Opcode, arg: u64) -> Option<Instruction> {
    let mut ops = instructions(plan.code(code));
    let base = ops.next()?.ok()?;
    let project = ops.next()?.ok()?;
    let returned = ops.next()?.ok()?.op == Opcode::Return && ops.next().is_none();
    (project.op == op && project.args[0] == arg && returned).then_some(base)
}

// An entry row comes from the router's stack or the stack of one of its tabs.
pub(crate) fn entries(plan: &Plan, id: RegionsId, tabs_only: bool) -> Option<()> {
    let stack = plan.region(id);
    let keyed = |code| {
        projection(plan, code, Opcode::Field, 0)
            .is_some_and(|i| i.op == Opcode::LoadItem && i.args[0] == 0)
    };
    if stack.kind != RegionKind::Each || !keyed(stack.key) {
        return None;
    }
    let router = u64::from(plan.router?.0);
    let is_router = |load: Instruction| load.op == Opcode::LoadSlot && load.args[0] == router;
    if !tabs_only
        && projection(plan, stack.subject, Opcode::Call, Stdlib::Stack as u64)
            .is_some_and(is_router)
    {
        return Some(());
    }
    let tab =
        projection(plan, stack.subject, Opcode::Field, 1).filter(|i| i.op == Opcode::LoadItem)?;
    let scope = Scope::at_arm(plan, stack.arm?);
    let tabs = plan.region(scope.frame_region(tab.args[0])?);
    let tab_source = projection(plan, tabs.subject, Opcode::Field, 1)?;
    (tabs.kind == RegionKind::Each && is_router(tab_source) && keyed(tabs.key)).then_some(())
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
            && !scroll_kinds(plan).is_empty()
            && (0..plan.regions.len()).any(|i| entries(plan, RegionsId(i as u32), true).is_some())
    })
}

pub(crate) fn frame(plan: &Plan, code: Code, scope: &Scope) -> Option<u64> {
    if !enabled(plan) {
        return None;
    }
    let depth = entry_depth(plan, code)?;
    entries(plan, scope.frame_region(depth)?, true)?;
    Some(depth + u64::from(scope.shift()))
}

pub(crate) fn entry_depth(plan: &Plan, code: Code) -> Option<u64> {
    let mut ops = instructions(plan.code(code));
    let entry = ops.next()?.ok()?;
    let id = ops.next()?.ok()?;
    let stringify = ops.next()?.ok()?;
    let end = ops.next()?.ok()?;
    (entry.op == Opcode::LoadItem
        && id.op == Opcode::Field
        && id.args[0] == 0
        && stringify.op == Opcode::Call
        && stringify.args[0] == Stdlib::ToString as u64
        && end.op == Opcode::Return
        && ops.next().is_none())
    .then_some(entry.args[0])
}

const MOUNT: &str = "if(!node._door){";
const ROW: &str = "node._press=row.press;";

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

pub(crate) fn dom(source: String, remove: &str, inert: &str) -> Result<String, String> {
    let source = replace_once(&source, MOUNT, &format!("{MOUNT}routeScrollAdd(node);"))?;
    let row = format!("{ROW}{inert}");
    let source = replace_once(
        &source,
        &row,
        &format!(
            "{row}if(row.scrollFrame!==undefined)routeScrollFrames.set(node,row.scrollFrame);"
        ),
    )?;
    replace_once(
        &source,
        remove,
        &format!(
            "if(old.size)routeScrollDrop(old.values());{remove}if(parent===r)routeScrollMounted();"
        ),
    )
}

#[test]
fn seeded_scroller_lifecycle_hooks_require_one_anchor() {
    let source = &crate::control_emission::row_runtime();
    let remove = "for(const node of old.values())node.remove();";
    assert!(dom(source.into(), remove, "").is_ok());
    for anchor in [MOUNT, ROW, remove] {
        for seed in [String::new(), anchor.repeat(2)] {
            assert!(dom(source.replace(anchor, &seed), remove, "")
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

// Only the active tree is walked; retained rows behind an inert tab are never visited.
pub(crate) const SCROLL_RUNTIME: &str = r#"
let routeScrollEpoch=0,routeScrollWaiting=null;const routeScrollObserver=new MutationObserver(()=>{if(routeScrollWaiting===historyEntry().key)routeScrollRestore(true);});
function routeScrollers(){const rows=[];function visit(node){if(node.inert||node.hidden)return;if(routeScrollKinds.includes(parseInt(node.dataset.k?.slice(1))))rows.push(node);for(const child of node.children)visit(child);}visit(r);return rows;}
function routeScrollRestore(restore){routeScrollObserver.disconnect();if(!restore)routeScrollWaiting=null;/*native-pop{*/entry=historyEntry();/*}else{*//*}native-pop*/const epoch=++routeScrollEpoch,/*native-pop{*//*}else{*/key=historyEntry().key,/*}native-pop*/saved=restore?current().scroll:null;requestAnimationFrame(()=>{if(epoch!==routeScrollEpoch||/*native-pop{*/entry.key/*}else{*/key/*}native-pop*/!==historyEntry().key||!r.isConnected)return;let waiting=false;for(const node of routeScrollers()){node.scrollLeft=0;node.scrollTop=0;}for(const [path,x,y,frame]of saved?.nodes||[]){const node=routeNode(path,saved.visit,frame);if(routeVisible(node)){node.scrollLeft=x;node.scrollTop=y;if(node.scrollLeft!==x||node.scrollTop!==y)waiting=true;}else waiting=true;}const [left,top]=saved?.window||[0,0];if((saved||!restore)&&(scrollX!==left||scrollY!==top))scrollTo({left,top,behavior:'instant'});if(saved&&(scrollX!==saved.window[0]||scrollY!==saved.window[1]))waiting=true;routeScrollWaiting=waiting?/*native-pop{*/entry.key/*}else{*/key/*}native-pop*/:null;if(waiting)routeScrollObserver.observe(r,{subtree:true,childList:true,attributes:true,characterData:true});});}
function routeScrollCancel(){routeScrollWaiting=null;routeScrollEpoch++;routeScrollObserver.disconnect();}
addEventListener('wheel',routeScrollCancel,{passive:true});addEventListener('touchmove',routeScrollCancel,{passive:true});
r.addEventListener('load',()=>{if(routeScrollWaiting)routeScrollRestore(true);},true);
"#;

pub(crate) fn scroll_kinds(plan: &Plan) -> Vec<usize> {
    use exact_kernel::{NodeType, StyleId};
    plan.nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            [NodeType::ScrollView as u8, NodeType::List as u8].contains(&n.node_type)
                || n.bindings.iter().any(|b| {
                    let b = plan.binding(b);
                    b.kind == exact_plan::BindingKind::Style
                        && [StyleId::OverflowX as u16, StyleId::OverflowY as u16].contains(&b.id)
                })
        })
        .map(|(i, _)| i)
        .collect()
}
