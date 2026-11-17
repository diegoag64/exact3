//! Build-time input sets bound the walk before it enters a retained subtree.
use crate::{expr::Scope, plan::Plan};
use exact_plan::{ArmsId, Code, NodesId, Opcode};
use std::collections::BTreeSet;
pub(crate) fn selection(plan: &Plan) -> (bool, bool) {
    let codes = crate::regions::codes(plan);
    let ops = crate::active::walk(plan, codes);
    let written = ops
        .iter()
        .filter(|i| i.op == Opcode::StoreSlot)
        .map(|i| i.args[0] as u32)
        .collect::<BTreeSet<_>>();
    let derive = ops.iter().any(|i| i.op == Opcode::LoadDerive)
        || plan.derives.iter().filter(|d| d.owner.is_none()).any(|d| {
            (plan.facts.route_arms.is_none()
                || !crate::active::access(plan, d.body, Opcode::LoadSlot).is_disjoint(&written))
                && crate::resource::guarded(plan, Some(d.body))
        });
    let retained = plan.regions.iter().any(|r| {
        r.kind == exact_plan::RegionKind::Each && crate::regions::included(plan, r.parent, r.arm)
    });
    (derive, derive || retained)
}
pub(crate) const RUNTIME: &str = include_str!("bindings.js");

pub(crate) fn value(
    plan: &Plan,
    code: Code,
    scope: &Scope,
    site: &str,
    value: String,
    development: bool,
) -> Result<String, String> {
    let dynamic = crate::active::walk(plan, vec![code]).iter().any(|i| {
        matches!(
            i.op,
            Opcode::LoadSlot
                | Opcode::LoadDerive
                | Opcode::LoadResource
                | Opcode::LoadItem
                | Opcode::LoadIndex
                | Opcode::LoadBound
                | Opcode::PendingResource
                | Opcode::FailedResource
                | Opcode::FailureResource
                | Opcode::PendingMutation
                | Opcode::FailedMutation
                | Opcode::FailureMutation
        )
    });
    if !dynamic {
        return Ok(value);
    }
    let value = if development {
        format!("($work.bindings++,{value})")
    } else {
        value
    };
    if !plan.facts.binding_graph.get() {
        return Ok(value);
    }
    let inputs = crate::derive::inputs(plan, code, scope)?;
    Ok(format!(
        "kept({},k,{inputs},()=>{value})",
        crate::resource::quote(site)
    ))
}

pub(crate) fn inputs(plan: &Plan, codes: Vec<Code>, scope: &Scope) -> Result<String, String> {
    let mut values = BTreeSet::new();
    for i in crate::active::walk(plan, codes) {
        let id = i.args[0] as u32;
        let value = match i.op {
            Opcode::LoadSlot if plan.router.is_some_and(|r| r.0 == id) => "nav".into(),
            Opcode::LoadSlot => {
                let index = crate::resource::slots(plan)
                    .binary_search(&id)
                    .map_err(|_| "binding dependency slot")?;
                if plan.slots[id as usize].owner.is_some() {
                    format!("bindingVersions[{index}]")
                } else {
                    format!("s{index}")
                }
            }
            Opcode::LoadResource => format!("resources[{id}].value"),
            Opcode::PendingResource => format!("resources[{id}].pending"),
            Opcode::FailedResource => format!("resources[{id}].failed"),
            Opcode::FailureResource => format!("resources[{id}].failure"),
            Opcode::PendingMutation => format!("mutations[{id}].pending"),
            Opcode::FailedMutation | Opcode::FailureMutation => format!("mutations[{id}].failure"),
            _ => continue,
        };
        values.insert(value);
    }
    values.extend(scope.values(plan));
    if plan.facts.development {
        values.insert("hostStyles".into());
    }
    Ok(format!(
        "[{}]",
        values.into_iter().collect::<Vec<_>>().join(",")
    ))
}
fn codes(plan: &Plan, parent: Option<NodesId>, arm: Option<ArmsId>) -> Vec<Code> {
    let mut all = vec![];
    for (id, node) in plan
        .nodes_at(parent, arm)
        .filter(|(_, n)| crate::regions::included(plan, n.parent, n.arm))
    {
        all.extend(node.bindings.iter().map(|b| plan.binding(b).expr));
        all.extend(codes(plan, Some(NodesId(id as u32)), arm));
    }
    for (_, r) in plan
        .regions_at(parent, arm)
        .filter(|(_, r)| crate::regions::included(plan, r.parent, r.arm))
    {
        all.extend([r.subject, r.key]);
        for arm in r.arms.iter() {
            all.extend(codes(plan, None, Some(arm)));
        }
    }
    all
}
pub(crate) fn row(plan: &Plan, id: usize, scope: &Scope, row: String) -> Result<String, String> {
    if !plan.facts.binding_graph.get() {
        return Ok(row);
    }
    let node = plan.node(NodesId(id as u32));
    let mut all = codes(plan, Some(NodesId(id as u32)), node.arm);
    all.extend(node.bindings.iter().map(|b| plan.binding(b).expr));
    let mut deps = inputs(plan, all, scope)?;
    if plan.router.is_some()
        && node.bindings.iter().any(|b| {
            let b = plan.binding(b);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_kernel::PropId::NavigationKey as u16
        })
    {
        deps.pop();
        if deps.len() > 1 {
            deps.push(',');
        }
        deps.push_str("nav]");
    }
    Ok(format!("kept('n{id}',k,{deps},()=>({row}))"))
}
pub(crate) fn hidden(
    plan: &Plan,
    id: usize,
    scope: &Scope,
    inert: &str,
    body: String,
) -> Result<String, String> {
    if !plan.facts.binding_graph.get() || inert.is_empty() {
        return Ok(body);
    }
    let node = plan.node(NodesId(id as u32));
    let deps = inputs(plan, codes(plan, Some(NodesId(id as u32)), node.arm), scope)?;
    let inert = inert
        .strip_prefix(",inert:")
        .ok_or("hidden region needs its declared inert expression")?;
    Ok(format!("region({id},k,!({inert}),()=>{deps},()=>{body})"))
}
pub(crate) fn dom(source: &str) -> Result<String, String> {
    let mut source = source.to_owned();
    let has_input = source.contains("input(node);");
    for (from,to) in [
        ("node._door=e=>r.contains(node)&&node._press?node._press(e):'Dropped';",if has_input {"node._door=e=>{const result=r.contains(node)&&node._press?node._press(e):'Dropped';if(result!=='Dropped'&&node.tagName.toLowerCase()==='input'&&node.model!==undefined&&!node.composing&&node.value!==node.model)node.value=node.model;return result;};"}else{"node._door=e=>r.contains(node)&&node._press?node._press(e):'Dropped';"}),
        ("const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));","const old=new Map();for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);"),
        ("function patch(parent,rows){","function patch(parent,rows){if(parent._rows===rows)return;parent._rows=rows;"),
        ("old.delete(row.key);if(!node)","old.delete(row.key);if(node&&node._row===row){if(node!==cursor)parent.insertBefore(node,cursor);else cursor=cursor.nextElementSibling;continue;}if(!node)"),
        ("node._press=row.press;","node._row=row;node._press=row.press;"),
        ("if(row.text!==undefined){if(node.textContent!==String(row.text))node.textContent=String(row.text);}","if(row.text!==undefined){const value=String(row.text);node._text??=node.firstChild;if(node._text){if(node._text.data!==value)node._text.data=value;}else if(node.textContent!==value){node.textContent=value;node._text=node.firstChild;}}"),
    ] {source=crate::active::events::replace_once(&source,from,to)?;}
    Ok(source)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeded_binding_hooks_require_each_anchor_once() {
        let source = include_str!("mutation-dom.js");
        assert!(dom(source).is_ok());
        for from in [
            "node._door=e=>r.contains(node)&&node._press?node._press(e):'Dropped';",
            "const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));",
            "function patch(parent,rows){",
            "old.delete(row.key);if(!node)",
            "node._press=row.press;",
        ] {
            for to in [String::new(), from.repeat(2)] {
                assert!(dom(&source.replace(from, &to)).is_err());
            }
        }
    }
}

pub(crate) fn runtime(scoped: bool) -> Result<String, String> {
    if !scoped {
        return Ok(RUNTIME.into());
    }
    scoped_runtime(RUNTIME)
}
fn scoped_runtime(source: &str) -> Result<String, String> {
    let mut runtime = source.to_owned();
    for (from,to,count) in [
        ("return old.value;","{scopeKeep(identity,old.scope);return old.value;}",2),
        ("const value=compute();","const captured=String(id).startsWith('binding:')?{value:compute()}:scopeCapture(identity,compute),value=captured.value;",2),
        ("{inputs,value}","{inputs,value,scope:captured.scope}",2),
        ("if(!visible)return old?.value||[];","if(!visible){scopeKeep(identity,old?.scope);return old?.value||[];}",1),
    ]{if runtime.matches(from).count()!=count{return Err(format!("binding scope hook needs {count} copies: {from}"))}runtime=runtime.replace(from,to);}
    Ok(runtime)
}

const SCOPE_INSTANCE_HOOKS:&[(&str,&str)]=&[
    ("routeSeen=new Set()","routeSeen=scopeNew(),acceptedScope=null"),
    ("routeSeen.add(identity)","routeSeen.locals.add(identity)"),
    ("routeLocal(slot,key).value=value;","const local=routeLocal(slot,key);if(!equal(local.value,value)){local.value=value;bindingVersions[slot]++;}"),
];
const SCOPE_COMMIT_HOOKS: &[(&str, &str)] = &[
    (
        "function turn(body){",
        "function turn(body){routeSeen=scopeNew();",
    ),
    ("routeSeen=new Set();return", "routeSeen=scopeNew();return"),
    (
        "for(const key of routeLocals.keys())if(!routeSeen.has(key))routeLocals.delete(key);",
        "scopeRetire(acceptedScope,routeSeen);acceptedScope=routeSeen;",
    ),
    (
        "instances:structuredClone(routeLocals)",
        "instances:structuredClone(routeLocals),bindingVersions:bindingVersions.slice()",
    ),
    (
        "routeLocals=saved.instances;",
        "routeLocals=saved.instances;bindingVersions=saved.bindingVersions;",
    ),
];
fn hooks(source: &str, rows: &[(&str, &str)]) -> Result<String, String> {
    let mut source = source.to_owned();
    for (from, to) in rows {
        source = crate::active::events::replace_once(&source, from, to)?;
    }
    Ok(source)
}
pub(crate) fn scope_runtime(runtime: &str, slots: usize) -> Result<String, String> {
    Ok(format!(
        "{}let bindingVersions=Array({slots}).fill(0);{}",
        include_str!("binding-scopes.js"),
        hooks(runtime, SCOPE_INSTANCE_HOOKS)?
    ))
}
pub(crate) fn scope_wire(script: &str) -> Result<String, String> {
    hooks(script, SCOPE_COMMIT_HOOKS)
}
#[test]
fn seeded_scope_hooks_refuse_missing_and_duplicate_anchors() {
    for rows in [SCOPE_INSTANCE_HOOKS, SCOPE_COMMIT_HOOKS] {
        let source = rows
            .iter()
            .map(|(from, _)| *from)
            .collect::<Vec<_>>()
            .join(";");
        assert!(hooks(&source, rows).is_ok());
        for (from, _) in rows {
            for to in [String::new(), from.repeat(2)] {
                assert!(hooks(&source.replace(from, &to), rows).is_err());
            }
        }
    }
    for marker in [
        "return old.value;",
        "const value=compute();",
        "{inputs,value}",
        "if(!visible)return old?.value||[];",
    ] {
        let mut missing = RUNTIME.replacen(marker, "", 1);
        assert!(scoped_runtime(&missing).is_err());
        missing.push_str(marker);
        missing.push_str(marker);
        assert!(scoped_runtime(&missing).is_err());
    }
}
