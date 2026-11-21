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
    let tabs = entry_tabs(plan, id)?;
    (!tabs_only || tabs.is_some()).then_some(())
}

pub(super) fn entry_tabs(plan: &Plan, id: RegionsId) -> Option<Option<RegionsId>> {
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
    if projection(plan, stack.subject, Opcode::Call, Stdlib::Stack as u64).is_some_and(is_router) {
        return Some(None);
    }
    let tab =
        projection(plan, stack.subject, Opcode::Field, 1).filter(|i| i.op == Opcode::LoadItem)?;
    let scope = Scope::at_arm(plan, stack.arm?);
    let tabs_id = scope.frame_region(tab.args[0])?;
    let tabs = plan.region(tabs_id);
    let tab_source = projection(plan, tabs.subject, Opcode::Field, 1)?;
    (tabs.kind == RegionKind::Each && is_router(tab_source) && keyed(tabs.key))
        .then_some(Some(tabs_id))
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    *plan.facts.scroll_retention.get_or_init(|| {
        plan.facts.cold_region.is_none()
            && crate::routes::joined(plan)
            && (crate::routes::split::selected(plan) || !crate::regions::eligible(plan))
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

// Only the active tree is walked; retained rows behind an inert tab are never visited.
// Task placement leaves the frame epoch and retry state alone. Each pass captures
// the covered pane before it places or queues the reset. The accepted turn
// passes its kept pane to the next placement, including a link's finally block.
// CSS can see a resize before the published media-query object does.
pub(crate) const SCROLL_RUNTIME: &str = r#"
let routeScrollEpoch=0,routeScrollWaiting=null;/*split-top{*/let routeScrollPreserved,scrollOutside/*split-placement{*/,routeScrollKeep/*}else{*//*}split-placement*/;/*}else{*//*}split-top*/const routeScrollObserver=new MutationObserver(()=>{if(routeScrollWaiting===historyEntry().key)routeScrollRestore(true);});
/*split-top{*/function routeScrollFinishList(pane){
  if(routeScrollWaiting!==historyEntry().key)return;
  if(scrollOutside)routeScrollPreserved=pane;
  else /*scroll-task{*/scrollCancel/*}else{*/routeScrollCancel/*}scroll-task*/();
}
function routeScrollResize(publish){
  const earlier=routeScrollObserver.takeRecords();
  try{publish();}finally{
    routeScrollObserver.takeRecords();
    if(earlier.length&&routeScrollWaiting===historyEntry().key)routeScrollRestore(true);
  }
}/*}else{*//*}split-top*/
function routeScrollers(/*split-top{*/skip/*}else{*//*}split-top*/){const rows=[];function visit(node){if(/*split-top{*/node===skip||routeSplitHidden(node)/*}else{*/node.inert||node.hidden/*}split-top*/)return;if(routeScrollKinds.includes(parseInt(node.dataset.k?.slice(1))))rows.push(node);for(const child of node.children)visit(child);}visit(r);return rows;}
function routeScrollRestore(restore/*scroll-task{*/,task/*}else{*//*}scroll-task*//*split-placement{*/,skip=routeScrollKeep/*}else{*//*}split-placement*/){/*split-placement{*/routeScrollKeep=0;/*}else{*//*}split-placement*//*retained-scroll{*/const selection=routeScrollSelection;/*scroll-task{*//*}else{*/routeScrollSelection=undefined;/*}scroll-task*//*}else{*//*}retained-scroll*//*scroll-task{*/if(!task){/*}else{*//*}scroll-task*//*retained-scroll{*/routeScrollSelection=undefined;/*}else{*//*}retained-scroll*/routeScrollObserver.disconnect();if(!restore)routeScrollWaiting=null;/*native-pop{*/entry=historyEntry();/*}else{*//*}native-pop*//*scroll-task{*/}/*}else{*//*}scroll-task*/const epoch=/*scroll-task{*/task||/*}else{*//*}scroll-task*/++routeScrollEpoch,/*native-pop{*//*}else{*/key=/*scroll-task{*/task||/*}else{*//*}scroll-task*/historyEntry().key,/*}native-pop*/saved=restore?current().scroll:null;/*split-top{*//*split-placement{*/skip||=/*}else{*/const skip=/*}split-placement*/restore?(routeScrollWaiting===historyEntry().key?routeScrollPreserved:routeSplitRetained):routeSplitPane?.dataset.routeTop==='false'?routeSplitPane:undefined;/*}else{*//*}split-top*/
/*scroll-task{*/(task?apply=>apply():requestAnimationFrame)/*}else{*/requestAnimationFrame/*}scroll-task*/(()=>{if(/*scroll-task{*/!task&&(/*}else{*//*}scroll-task*/epoch!==routeScrollEpoch||/*native-pop{*/entry.key/*}else{*/key/*}native-pop*/!==historyEntry().key||!r.isConnected/*scroll-task{*/)/*}else{*//*}scroll-task*/)return;let waiting/*scroll-task{*//*}else{*/=false/*}scroll-task*//*split-top{*/,outside=false;
const listPath=saved?.nodes?.length&&routeSplitShown?routePath(routeSplitPane):null;
const waitAt=path=>{waiting=true;outside||=!listPath?.length||!listPath.every((key,i)=>key===path[i]);};
/*}else{*/;/*}split-top*/for(const node of /*retained-scroll{*/selection&&!restore?routeScrollReset(selection/*split-top{*/,skip/*}else{*//*}split-top*/):/*}else{*//*}retained-scroll*/routeScrollers(/*split-top{*/skip/*}else{*//*}split-top*/)){node.scrollLeft=0;node.scrollTop=0;}for(const [path,x,y/*frame-record{*/,frame/*}else{*//*}frame-record*/]of saved?.nodes||[]){const node=routeNode(path/*frame-record{*/,saved.visit,frame/*}else{*//*}frame-record*//*split-top{*/,skip||true/*}else{*//*}split-top*/);/*split-top{*/if(node===false)continue;/*}else{*//*}split-top*/if(routeVisible(node)){node.scrollLeft=x;node.scrollTop=y;if(node.scrollLeft!==x||node.scrollTop!==y)/*split-top{*/waitAt(path)/*}else{*/waiting=true/*}split-top*/;}else /*split-top{*/waitAt(path)/*}else{*/waiting=true/*}split-top*/;}const [left,top]=saved?.window||[0,0];if(/*scroll-task{*/task||/*}else{*//*}scroll-task*/(saved||!restore)&&(scrollX!==left||scrollY!==top))scrollTo({left,top,behavior:'instant'});/*scroll-task{*/if(task)return;/*}else{*//*}scroll-task*/if(saved&&(scrollX!==/*scroll-task{*/left||scrollY!==top/*}else{*/saved.window[0]||scrollY!==saved.window[1]/*}scroll-task*/))/*split-top{*/waiting=outside=true/*}else{*/waiting=true/*}split-top*/;/*split-top{*/scrollOutside=outside;routeScrollPreserved=waiting?skip:undefined;/*}else{*//*}split-top*/routeScrollWaiting=waiting?/*native-pop{*/entry.key/*}else{*/key/*}native-pop*/:null;if(waiting)routeScrollObserver.observe(r,{subtree:true,childList:true,attributes:true,characterData:true});});}
function /*scroll-task{*/scrollCancel/*}else{*/routeScrollCancel/*}scroll-task*/(){routeScrollWaiting=null;/*split-top{*/routeScrollPreserved=undefined;scrollOutside=false;/*}else{*//*}split-top*/routeScrollEpoch++;routeScrollObserver.disconnect();}
addEventListener('wheel',/*scroll-task{*/scrollCancel/*}else{*/routeScrollCancel/*}scroll-task*/,{passive:true});addEventListener('touchmove',/*scroll-task{*/scrollCancel/*}else{*/routeScrollCancel/*}scroll-task*/,{passive:true});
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

pub(crate) fn scroll_session(
    plan: &Plan,
    kinds: &[usize],
    retained: bool,
    task: bool,
    carry: bool,
    landing: &str,
) -> Result<String, String> {
    use crate::routes::select_template;
    use serde_json::json;
    const FOCUS: &str = "{focus,focusVisit:routeTop()[0],focusFrame:/*frame-record{*/routeOwner(node)/*}else{*/null/*}frame-record*/}";
    const SCROLL: &str = "if(routeScrollWaiting!==historyEntry().key)(fields??={}).scroll={visit:routeTop()[0],window:[scrollX,scrollY],nodes:routeScrollers().map(n=>[routePath(n),n.scrollLeft,n.scrollTop,/*frame-record{*/routeOwner(n)/*}else{*/null/*}frame-record*/])};";
    let (runtime, capture, restore, commit) = if kinds.is_empty() {
        (
            String::new(),
            format!("if(focus.length)writeRecord({FOCUS});"),
            "",
            "if(published&&changed&&!traversing/*native-pop{*/&&!target/*}else{*//*}native-pop*/)scrollTo({left:0,top:0,behavior:'instant'});",
        )
    } else {
        (
            format!("const routeScrollKinds={};{SCROLL_RUNTIME}", json!(kinds)),
            format!("let fields=focus.length?{FOCUS}:null;{SCROLL}if(fields)writeRecord(fields);"),
            "routeScrollRestore(true);",
            if task {
                "if(changed/*native-pop{*/&&!target/*}else{*//*}native-pop*/){/*split-placement{*/routeScrollKeep=traversing!==true&&now.length<old.length/*tabs{*/&&!tabChanged/*}else{*//*}tabs*/&&old[0][0]===now[0][0]&&old[0][2]===now[0][2]&&matchMedia(routeSplitMedia.media).matches&&routeSplitRetained;/*}else{*//*}split-placement*/if(published&&traversing!==true&&r.isConnected/*split-placement{*/&&!routeScrollKeep/*}else{*//*split-top{*/&&!(routeSplitRetained&&now.length<old.length/*tabs{*/&&!tabChanged/*}else{*//*}tabs*/)/*}else{*//*}split-top*//*}split-placement*/){routeScrollRestore(false,true);}if(!traversing)routeScrollRestore(!published&&!foreign);}"
            } else {
                "if(changed&&!traversing/*native-pop{*/&&!target/*}else{*//*}native-pop*/)routeScrollRestore(!published&&!foreign);"
            },
        )
    };
    let split = crate::routes::split::selected(plan);
    let carry = split && task && carry;
    let runtime = select_template(&runtime, "split-placement", carry);
    let runtime = select_template(&runtime, "scroll-task", task);
    let runtime = select_template(&runtime, "split-top", split);
    let mut runtime = select_template(&runtime, "retained-scroll", retained);
    if retained {
        runtime.push_str(include_str!("route-retained-scroll.js"));
    }
    let source = include_str!("route-session.js");
    let session = select_template(source, "route-scroll", !kinds.is_empty());
    let session = select_template(&session, "split-scroll-reader", split && !kinds.is_empty());
    let source = [
        session.as_str(),
        r#"function routeCapture(){if(!published||traversing||publishing/*native-pop{*/||pending/*}else{*//*}native-pop*/||routeAddress()!==routeTop()[2])return;
const node=document.activeElement,focus=routePath(node);"#,
        &capture,
        r#"}
function routeHeading(node=r,within=false){if(/*split-top{*/node.matches('[data-route-top=false]')||/*}else{*//*}split-top*/node.inert||node.hidden)return;within||=!!node.getAttribute('data-route-frame');if(within&&(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading'))return routeVisible(node)?node:null;for(const child of node.children){const heading=routeHeading(child,within);if(heading)return heading;}}
function routeRestore(record=current()){let node=routeNode(record.focus/*frame-record{*/,record.focusVisit,record.focusFrame/*}else{*//*}frame-record*/);if(!routeVisible(node)){node=routeHeading()||routeHeading(r,true);if(node)node.setAttribute('tabindex','-1');}node?.focus({preventScroll:true});"#,
        restore,
        if retained { "routeScrollConfirm(false,routeTop());" } else { "" },
        "}\n",
        &runtime,
        landing,
        include_str!("route-commit.js"),
        "  ",
        if retained { "/*native-pop{*/if(!target)/*}else{*//*}native-pop*/routeScrollConfirm(tabChanged,top);" } else { "" },
        &select_template(commit, "tabs", crate::routes::expanded(plan)),
        &select_template(include_str!("route-receipt.js"), "route-scroll", !kinds.is_empty()),
    ]
    .concat();
    let source = select_template(&source, "split-placement", carry);
    Ok(select_template(&source, "split-top", split))
}
