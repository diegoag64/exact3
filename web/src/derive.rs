//! The declared dependency graph is emitted data, not discovered by executing a derive.
use crate::{expr::Scope, plan::Plan, resource::slots};
use exact_plan::{Code, Opcode};
use exact_runner::vm::instructions;
use std::collections::BTreeSet;

pub(crate) fn equality() -> &'static str {
    crate::expr::HELPERS
        .iter()
        .find(|(name, _)| *name == "equal")
        .unwrap()
        .1
}

pub(crate) const RUNTIME: &str = include_str!("derive.js");

pub(crate) fn runtime(scoped: bool) -> Result<String, String> {
    if !scoped {
        return Ok(RUNTIME.into());
    }
    crate::active::events::replace_once(
        RUNTIME,
        "const identity=id+'|'+key,old=deriveCache.get(identity);",
        "const identity=id+'|'+key;scopeUse('d',identity);const old=deriveCache.get(identity);",
    )
}

pub(crate) fn inputs(plan: &Plan, code: Code, scope: &Scope) -> Result<String, String> {
    let mut inputs = BTreeSet::new();
    let conditional = instructions(plan.code(code))
        .any(|i| i.is_ok_and(|i| matches!(i.op, Opcode::JumpIfFalse | Opcode::JumpIfNone)));
    let ops = if conditional {
        crate::active::walk(plan, vec![code])
    } else {
        instructions(plan.code(code)).map(Result::unwrap).collect()
    };
    for i in ops {
        let id = i.args[0] as u32;
        let value = match i.op {
            Opcode::LoadSlot if plan.router.is_some_and(|r| r.0 == id) => "nav".into(),
            Opcode::LoadSlot => format!(
                "s{}",
                slots(plan).binary_search(&id).map_err(|_| "derive slot")?
            ),
            Opcode::LoadDerive if !conditional => call(plan, id, scope)?,
            Opcode::LoadResource => format!("resources[{id}].value"),
            Opcode::PendingResource => format!("resources[{id}].pending"),
            Opcode::FailedResource => format!("resources[{id}].failed"),
            Opcode::FailureResource => format!("resources[{id}].failure"),
            Opcode::PendingMutation => format!("mutations[{id}].pending"),
            Opcode::FailedMutation | Opcode::FailureMutation => format!("mutations[{id}].failure"),
            _ => continue,
        };
        inputs.insert(value);
    }
    // A lexical frame is an explicit input, including a row and its index.
    inputs.extend(scope.values(plan));
    Ok(format!(
        "[{}]",
        inputs.into_iter().collect::<Vec<_>>().join(",")
    ))
}

pub(crate) fn call(plan: &Plan, id: u32, scope: &Scope) -> Result<String, String> {
    let d = &plan.derives[id as usize];
    let owner = scope.owner(plan, d.owner)?;
    let args = if d.owner.is_none() {
        String::new()
    } else if crate::routes::joined(plan) {
        if crate::expr::indexed(plan) {
            format!(
                "items.slice({}),indices.slice({})",
                owner.shift(),
                owner.shift()
            )
        } else {
            format!("items.slice({})", owner.shift())
        }
    } else {
        owner.values(plan).join(",")
    };
    if !plan.facts.derive_functions.borrow().contains_key(&id) {
        let mut declared = d.owner.map(|a| Scope::at_arm(plan, a)).unwrap_or_default();
        declared.turns = true;
        let body = crate::expr::lower(plan, d.body, &declared)?;
        let body = if crate::resource::guarded(plan, None) {
            format!(
                "finite({body},{})",
                crate::resource::quote(plan.str(d.name))
            )
        } else {
            body
        };
        let body = if plan.facts.development {
            format!("($work.derives[{id}]=($work.derives[{id}]||0)+1,{body})")
        } else {
            body
        };
        let deps = inputs(plan, d.body, &declared)?;
        let params = if d.owner.is_none() {
            String::new()
        } else if crate::routes::joined(plan) {
            if crate::expr::indexed(plan) {
                "items,indices".into()
            } else {
                "items".into()
            }
        } else {
            declared.values(plan).join(",")
        };
        let locals = crate::active::access(plan, d.body, Opcode::LoadSlot)
            .into_iter()
            .filter_map(|slot| {
                plan.slots[slot as usize].owner?;
                let index = slots(plan).binary_search(&slot).ok()?;
                Some(format!("const s{index}=routeLocal({index},k).value;"))
            })
            .collect::<String>();
        let definition =
            format!(
            "function d{id}(k{}{params}){{{}{locals}return derived({id},k,{deps},()=>{body});}}",
            if params.is_empty() { "" } else { "," },
            if d.owner.is_some() && crate::routes::joined(plan) { "const v=items[0];" } else { "" }
        );
        plan.facts
            .derive_functions
            .borrow_mut()
            .insert(id, definition);
    }
    Ok(format!(
        "d{id}({}{}{args})",
        if d.owner.is_none() { "''" } else { "k" },
        if args.is_empty() { "" } else { "," }
    ))
}
// The copied runner settles root derives even when no binding reads them.
// Preserve its refusal boundary for code which can trap; pure unread work stays absent.
pub(crate) fn validation(plan: &Plan) -> Result<String, String> {
    let mut checks = String::new();
    for (id, d) in plan
        .derives
        .iter()
        .enumerate()
        .filter(|(_, d)| d.owner.is_none())
    {
        if plan.facts.route_arms.is_some() {
            let writes = crate::active::walk(plan, crate::regions::codes(plan))
                .iter()
                .filter(|i| i.op == Opcode::StoreSlot)
                .map(|i| i.args[0] as u32)
                .collect::<BTreeSet<_>>();
            if crate::active::access(plan, d.body, Opcode::LoadSlot).is_disjoint(&writes) {
                continue;
            }
        }
        let traps = crate::resource::guarded(plan, Some(d.body))
            || crate::active::walk(plan, vec![d.body]).iter().any(|i| {
                i.op == Opcode::Call
                    && matches!(
                        exact_plan::Stdlib::from_wire(i.args[0] as u8),
                        Some(exact_plan::Stdlib::Range | exact_plan::Stdlib::ToFixed)
                    )
            });
        if traps {
            checks.push_str(&format!("{};", call(plan, id as u32, &Scope::default())?));
        }
    }
    Ok(checks)
}
#[cfg(test)]
#[path = "derive_tests.rs"]
mod tests;
