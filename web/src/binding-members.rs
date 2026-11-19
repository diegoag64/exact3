//! Covered views observe membership without evaluating their DOM bindings.
use crate::{
    expr::{lower, Scope},
    plan::Plan,
};
use exact_plan::{ArmsId, BindingKind, Code, NodesId, NodesRow, Opcode, RegionKind, RegionsId};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Membership {
    pub codes: Vec<Code>,
    pub collection: bool,
    pub visit: Option<(RegionsId, u64)>,
    pub arms: BTreeMap<String, Vec<Code>>,
    pub omit_empty: bool,
    pub deeper: bool,
}

pub(super) fn visit(plan: &Plan, node: &NodesRow, scope: &Scope) -> Option<(RegionsId, u64)> {
    let key = node.bindings.iter().map(|id| plan.binding(id)).find(|b| {
        b.kind == BindingKind::Prop && b.id == exact_kernel::PropId::NavigationKey as u16
    })?;
    let depth = crate::route_scroll::entry_depth(plan, key.expr)?;
    let region = scope.frame_region(depth)?;
    crate::route_scroll::entries(plan, region, false)?;
    Some((region, depth))
}

fn visit_name(plan: &Plan, code: Code, scope: &Scope, visit: RegionsId) -> Option<(u64, String)> {
    use Opcode::{Eq, Field, LoadItem, Return, Str};
    let ops = exact_runner::vm::instructions(plan.code(code))
        .map(Result::unwrap)
        .map(|i| (i.op, i.args[0]))
        .collect::<Vec<_>>();
    // The navigation key and the discriminator must read the same visit.
    match ops.as_slice() {
        [(LoadItem, depth), (Field, 1), (Str, name), (Eq, _), (Return, _)]
        | [(Str, name), (LoadItem, depth), (Field, 1), (Eq, _), (Return, _)]
            if scope.frame_region(*depth) == Some(visit) =>
        {
            plan.routes
                .iter()
                .find(|row| u64::from(row.name.0) == *name)
                .map(|row| (*depth, crate::resource::quote(plan.str(row.name))))
        }
        _ => None,
    }
}

// A guard with no members still runs in the existing walk. Ignore its inputs
// only when evaluating it cannot refuse or register a local owner.
fn simple_guard(plan: &Plan, code: Code) -> bool {
    exact_runner::vm::instructions(plan.code(code)).all(|i| {
        let i = i.unwrap();
        match i.op {
            Opcode::LoadSlot => plan.slots[i.args[0] as usize].owner.is_none(),
            Opcode::Bool
            | Opcode::Number
            | Opcode::Str
            | Opcode::LoadItem
            | Opcode::LoadIndex
            | Opcode::Eq
            | Opcode::Ne
            | Opcode::Not
            | Opcode::Return => true,
            _ => false,
        }
    })
}

pub(super) fn array(rows: &[String]) -> String {
    format!("[{}]", rows.join(","))
}

pub(super) fn tree(
    plan: &Plan,
    parent: Option<NodesId>,
    arm: Option<ArmsId>,
    scope: &Scope,
    membership: &mut Membership,
) -> Result<(Vec<String>, bool), String> {
    let mut rows = Vec::new();
    if parent.is_none() {
        for (i, id) in crate::resource::slots(plan).iter().enumerate() {
            if arm.is_some() && plan.slots[*id as usize].owner == arm {
                rows.push(format!("'l|'+JSON.stringify([{i},JSON.parse(k)])"));
            }
        }
    }
    let mut observes = !rows.is_empty();
    for (id, _) in plan
        .nodes_at(parent, arm)
        .filter(|(_, n)| crate::regions::included(plan, n.parent, n.arm))
    {
        if plan
            .facts
            .shapes
            .get()
            .is_some_and(|shapes| shapes.site(id).is_some())
        {
            continue;
        }
        let (child, observed) = tree(plan, Some(NodesId(id as u32)), arm, scope, membership)?;
        if membership.omit_empty {
            rows.extend(child);
        } else {
            rows.push(format!("...{}", array(&child)));
        }
        observes |= observed;
    }
    let joined = crate::routes::joined(plan);
    let indexed = crate::expr::indexed(plan);
    let frame = |body: Option<&str>, value: &str, index: &str| {
        let Some(body) = body else { return "[]".into() };
        if joined && indexed {
            format!("((items,indices)=>{body})([{value},...items],[{index},...indices])")
        } else if joined {
            format!("((items)=>{body})([{value},...items])")
        } else {
            body.to_owned()
        }
    };
    for (id, region) in plan
        .regions_at(parent, arm)
        .filter(|(_, r)| crate::regions::included(plan, r.parent, r.arm))
    {
        let subject = lower(plan, region.subject, scope)?;
        let v = scope.next(joined);
        let x = indexed.then(|| format!("x{}", v.trim_start_matches('v')));
        let mut arms = Vec::new();
        let mut observed = false;
        let guard = membership
            .visit
            .filter(|_| region.kind == RegionKind::When)
            .and_then(|(visit, shell_depth)| {
                let (depth, name) = visit_name(plan, region.subject, scope, visit)?;
                membership.deeper |= depth != shell_depth;
                (depth == shell_depth).then_some(name)
            });
        for (n, arm) in region.arms.iter().enumerate() {
            if plan
                .facts
                .route_arms
                .as_ref()
                .and_then(|a| a.get(&(id as u32)))
                .is_some_and(|selected| *selected != n)
            {
                arms.push((!membership.omit_empty).then(|| "[]".into()));
                continue;
            }
            let inner = match region.kind {
                RegionKind::Each => scope.with(Some(v.clone()), x.clone(), false),
                RegionKind::Match if n == 0 => {
                    scope.with(Some(v.clone()), None, subject.ends_with(".failure"))
                }
                _ => scope.with(None, None, false),
            }
            .in_region(id as u32);
            let start = membership.codes.len();
            let (body, child) = tree(plan, None, Some(arm), &inner, membership)?;
            if let Some(guard) = guard
                .as_ref()
                .filter(|_| n == 0 && membership.codes.len() > start)
            {
                let branch = membership.arms.entry(guard.clone()).or_default();
                branch.extend(membership.codes.drain(start..));
            }
            arms.push((child || !membership.omit_empty).then(|| array(&body)));
            observed |= child;
        }
        let empty = !observed && region.kind != RegionKind::Each;
        let simple = empty && simple_guard(plan, region.subject);
        // Empty branches with pure guards have no membership or refusal to observe.
        if membership.omit_empty && empty && (simple || guard.is_some()) {
            continue;
        }
        if !simple {
            membership.codes.push(region.subject);
            observes = true;
        }
        if region.kind == RegionKind::Each {
            membership.codes.push(region.key);
            membership.collection = true;
        }
        let body = |n| {
            arms.get(n).map_or_else(
                || (!membership.omit_empty).then_some("[]"),
                Option::as_deref,
            )
        };
        let (a, b) = (body(0), body(1));
        let value = match region.kind {
            RegionKind::When => format!(
                "({subject}?{}:{})",
                frame(a, "undefined", "undefined"),
                frame(b, "undefined", "undefined")
            ),
            RegionKind::Match => format!(
                "(({v})=>{v}===null?{}:{})({subject})",
                frame(b, "undefined", "undefined"),
                frame(a, &v, "undefined")
            ),
            RegionKind::Each => {
                let key = crate::resource::key_expr(
                    plan,
                    region.key,
                    &scope.with(Some(v.clone()), x.clone(), false),
                )?;
                let body = a.map_or_else(|| "['p|'+k]".into(), |a| format!("['p|'+k,...{a}]"));
                let prefix = format!("const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]]);return {body}");
                if joined && indexed {
                    format!("each({subject}.map((v,i)=>[v,i]),([v,x])=>{},([v,x],key)=>((items,indices,parentKey)=>{{{prefix}}})([v,...items],[x,...indices],k))",frame(Some(&key),"v","x"))
                } else if joined {
                    format!("each({subject},v=>{},(v,key)=>((items,parentKey)=>{{{prefix}}})([v,...items],k))",frame(Some(&key),"v","undefined"))
                } else {
                    let row = x.as_ref().map_or(v.clone(), |x| format!("[{v},{x}]"));
                    let subject = if indexed {
                        format!("{subject}.map((v,i)=>[v,i])")
                    } else {
                        subject
                    };
                    format!(
                        "each({subject},{row}=>{key},({row},key)=>((parentKey)=>{{{prefix}}})(k))"
                    )
                }
            }
        };
        rows.push(format!("...{value}"));
    }
    Ok((rows, observes))
}
