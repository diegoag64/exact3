//! Covered views observe membership without evaluating their DOM bindings.
use crate::{
    expr::{lower, Scope},
    plan::Plan,
};
use exact_plan::{ArmsId, Code, NodesId, Opcode, RegionKind};

#[derive(Default)]
pub(super) struct Membership {
    pub codes: Vec<Code>,
    pub collection: bool,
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

pub(super) fn tree(
    plan: &Plan,
    parent: Option<NodesId>,
    arm: Option<ArmsId>,
    scope: &Scope,
    membership: &mut Membership,
) -> Result<(String, bool), String> {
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
        rows.push(format!("...{child}"));
        observes |= observed;
    }
    let joined = crate::routes::joined(plan);
    let indexed = crate::expr::indexed(plan);
    let frame = |body: &str, value: &str, index: &str| {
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
        for (n, arm) in region.arms.iter().enumerate() {
            if plan
                .facts
                .route_arms
                .as_ref()
                .and_then(|a| a.get(&(id as u32)))
                .is_some_and(|selected| *selected != n)
            {
                arms.push("[]".into());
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
            let (body, child) = tree(plan, None, Some(arm), &inner, membership)?;
            arms.push(body);
            observed |= child;
        }
        if observed || region.kind == RegionKind::Each || !simple_guard(plan, region.subject) {
            membership.codes.push(region.subject);
            observes = true;
        }
        if region.kind == RegionKind::Each {
            membership.codes.push(region.key);
            membership.collection = true;
        }
        let empty = "[]".to_owned();
        let a = arms.first().unwrap_or(&empty);
        let b = arms.get(1).unwrap_or(&empty);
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
                let body = format!("['p|'+k,...{a}]");
                let prefix = format!("const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]]);return {body}");
                if joined && indexed {
                    format!("each({subject}.map((v,i)=>[v,i]),([v,x])=>{},([v,x],key)=>((items,indices,parentKey)=>{{{prefix}}})([v,...items],[x,...indices],k))",frame(&key,"v","x"))
                } else if joined {
                    format!("each({subject},v=>{},(v,key)=>((items,parentKey)=>{{{prefix}}})([v,...items],k))",frame(&key,"v","undefined"))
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
    Ok((format!("[{}]", rows.join(",")), observes))
}
