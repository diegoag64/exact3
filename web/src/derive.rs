//! The declared dependency graph is emitted data, not discovered by executing a derive.
use crate::{expr::Scope, plan::Plan, resource::slots};
use exact_plan::{Code, Opcode};
use exact_runner::vm::instructions;
use std::collections::BTreeSet;

pub(crate) fn equality() -> &'static str {
    crate::expr::Helper::Equal.source()
}

pub(crate) const RUNTIME: &str = include_str!("derive.js");

pub(crate) fn runtime(scoped: bool, journal: bool) -> Result<String, String> {
    let runtime = if journal {
        crate::active::events::replace_once(
            RUNTIME,
            "const deriveCache=new Map();",
            "const deriveCache=cacheTrack(new Map());",
        )?
    } else {
        RUNTIME.into()
    };
    if !scoped {
        return Ok(runtime);
    }
    crate::active::events::replace_once(
        &runtime,
        "const identity=id+'|'+key,old=deriveCache.get(identity);",
        "const identity=id+'|'+key;scopeUse('d',identity);const old=deriveCache.get(identity);",
    )
}

pub(crate) fn inputs(plan: &Plan, code: Code, scope: &Scope) -> Result<Vec<String>, String> {
    let mut inputs = BTreeSet::new();
    let conditional = instructions(plan.code(code))
        .any(|i| i.is_ok_and(|i| matches!(i.op, Opcode::JumpIfFalse | Opcode::JumpIfNone)));
    // Keep instruction adjacency while traversing conditional derives. Pulling
    // one here could evaluate an untaken branch and change its refusal boundary.
    let mut pending = vec![code];
    let mut seen = BTreeSet::new();
    while let Some(code) = pending.pop() {
        if !seen.insert((code.offset, code.len)) {
            continue;
        }
        let ops = instructions(plan.code(code))
            .map(Result::unwrap)
            .collect::<Vec<_>>();
        for (at, i) in ops.iter().enumerate() {
            let id = i.args[0] as u32;
            let value = match i.op {
                Opcode::LoadSlot if plan.router.is_some_and(|r| r.0 == id) => "nav".into(),
                Opcode::LoadSlot => scope.slot(
                    plan,
                    id,
                    slots(plan).binary_search(&id).map_err(|_| "derive slot")?,
                ),
                Opcode::LoadDerive if !conditional => call(plan, id, scope)?,
                Opcode::LoadDerive => {
                    pending.push(plan.derives[id as usize].body);
                    continue;
                }
                Opcode::LoadResource => format!("resources[{id}].value"),
                Opcode::PendingResource => format!("resources[{id}].pending"),
                Opcode::FailedResource => format!("resources[{id}].failed"),
                Opcode::FailureResource => format!("resources[{id}].failure"),
                Opcode::PendingMutation => format!("mutations[{id}].pending"),
                Opcode::FailedMutation | Opcode::FailureMutation => {
                    format!("mutations[{id}].failure")
                }
                _ => continue,
            };
            inputs.insert(projected(&ops[at + 1..], value));
        }
    }
    // A lexical frame is an explicit input, including a row and its index.
    if !scope.flat {
        inputs.extend(scope.values(plan));
    }
    Ok(inputs.into_iter().collect())
}

// A direct projection carries exactly the value read. Aliases and dynamic
// indexing retain their whole input; unioning both branches remains sound.
fn projected(ops: &[exact_runner::vm::Instruction], mut value: String) -> String {
    let mut rest = ops;
    if value == "nav"
        && rest.first().is_some_and(|i| {
            i.op == Opcode::Call
                && exact_plan::Stdlib::from_wire(i.args[0] as u8) == Some(exact_plan::Stdlib::Top)
        })
    {
        value = "routeTop()".into();
        rest = &rest[1..];
    }
    for i in rest.iter().take_while(|i| i.op == Opcode::Field) {
        value.push_str(&format!("?.[{}]", i.args[0]));
    }
    value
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
        let deps = crate::shapes::inputs(plan, &declared, inputs(plan, d.body, &declared)?);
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
    for (id, _) in plan
        .derives
        .iter()
        .enumerate()
        .filter(|(_, d)| d.owner.is_none())
    {
        if validates(plan, id as u32) {
            checks.push_str(&format!("{};", call(plan, id as u32, &Scope::default())?));
        }
    }
    Ok(checks)
}
// Root refusal checks have run before view preparation, so their equal values
// can cut off an enclosing subtree without entering its retained instances.
pub(crate) fn validates(plan: &Plan, id: u32) -> bool {
    let d = &plan.derives[id as usize];
    if d.owner.is_some() {
        return false;
    }
    if plan.facts.route_arms.is_some() {
        let writes = plan.facts.validation_writes.get_or_init(|| {
            crate::active::walk(plan, crate::regions::codes(plan))
                .iter()
                .filter(|i| i.op == Opcode::StoreSlot)
                .map(|i| i.args[0] as u32)
                .collect()
        });
        if crate::active::access(plan, d.body, Opcode::LoadSlot).is_disjoint(writes) {
            return false;
        }
    }
    validation_candidate(plan, d.body)
}

pub(crate) fn validation_candidate(plan: &Plan, body: Code) -> bool {
    crate::resource::guarded(plan, Some(body))
        || crate::active::walk(plan, vec![body]).iter().any(|i| {
            i.op == Opcode::Call
                && matches!(
                    exact_plan::Stdlib::from_wire(i.args[0] as u8),
                    Some(exact_plan::Stdlib::Range | exact_plan::Stdlib::ToFixed)
                )
        })
}

pub(crate) fn scalar_may_refuse(
    plan: &Plan,
    body: Code,
    actions: impl Iterator<Item = Code>,
) -> bool {
    if crate::resource::guarded(plan, Some(body)) {
        return true;
    }
    // Contract bounds toFixed's digits at admission. A range count can still
    // trap unless its operand and every possible writer stay within the VM bound.
    let ops = crate::active::walk(plan, vec![body]);
    let is_range = |op: &exact_runner::vm::Instruction| {
        op.op == Opcode::Call && op.args[0] == exact_plan::Stdlib::Range as u64
    };
    let mut ranges = ops.iter().enumerate().filter(|(_, op)| is_range(op));
    let Some((at, _)) = ranges.next() else {
        return false;
    };
    if ranges.next().is_some()
        || ops.iter().any(|op| {
            !is_range(op)
                && !matches!(
                    op.op,
                    Opcode::Number
                        | Opcode::LoadSlot
                        | Opcode::LoadDerive
                        | Opcode::Field
                        | Opcode::Return
                )
        })
    {
        return true;
    }
    let Some(count) = at.checked_sub(1).map(|i| &ops[i]) else {
        return true;
    };
    if count.op != Opcode::LoadSlot {
        return !range_literal(count);
    }
    let slot = count.args[0];
    let initial = instructions(plan.code(plan.slots[slot as usize].init)).next();
    !initial.is_some_and(|op| op.is_ok_and(|op| range_literal(&op)))
        || actions
            .into_iter()
            .any(|action| !bounded_range_writes(plan, action, slot))
}

fn range_literal(op: &exact_runner::vm::Instruction) -> bool {
    op.op == Opcode::Number
        && op.number.fract() == 0.0
        && (0.0..=f64::from(exact_runner::vm::MAX_LIST_STEPS)).contains(&op.number)
}

fn bounded_range_writes(plan: &Plan, action: Code, slot: u64) -> bool {
    let ops = instructions(plan.code(action))
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    let stores =
        |op: &exact_runner::vm::Instruction| op.op == Opcode::StoreSlot && op.args[0] == slot;
    !ops.iter().any(stores)
        || !ops.iter().any(|op| {
            matches!(
                op.op,
                Opcode::Jump
                    | Opcode::JumpIfFalse
                    | Opcode::JumpIfNone
                    | Opcode::Map
                    | Opcode::Filter
            )
        }) && ops
            .iter()
            .enumerate()
            .filter(|(_, op)| stores(op))
            .all(|(at, _)| at.checked_sub(1).is_some_and(|i| range_literal(&ops[i])))
}

#[cfg(test)]
#[path = "derive_tests.rs"]
mod tests;
