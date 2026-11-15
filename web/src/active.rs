//! Only live text dependencies and press bodies enter the activation closure.
use crate::lowering::{lower, Expr};
use exact_kernel::PropId;
use exact_plan::{BindingKind, NodesId, Plan};
use exact_runner::Runner;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Active {
    bindings: BTreeMap<u32, Expr>,
    handlers: BTreeMap<u32, Vec<(u32, Expr)>>,
    slots: BTreeMap<u32, Expr>,
}

impl Active {
    pub fn node(&mut self, runner: &Runner<()>, site: NodesId) -> Result<bool, String> {
        let plan = runner.plan();
        let node = plan.node(site);
        let mut marked = false;
        for id in node.bindings.iter() {
            let binding = plan.binding(id);
            // Static expressions need no translation. Unknown dynamic expressions refuse.
            let body = match lower(plan, binding.expr) {
                Ok(body) => body,
                Err(reason) => {
                    if reads_state(plan, binding.expr) {
                        return Err(reason);
                    }
                    continue;
                }
            };
            let mut slots = BTreeSet::new();
            body.value.slots(&mut slots);
            if !body.writes.is_empty() {
                return Err("a binding writes state".into());
            }
            if slots.is_empty() {
                continue;
            }
            if binding.kind != BindingKind::Prop || binding.id != PropId::Text as u16 {
                return Err("active non-text binding".into());
            }
            self.keep(plan, &slots)?;
            self.bindings.insert(site.0, body.value);
            marked = true;
        }
        for id in node.handlers.iter() {
            let handler = plan.handler(id);
            if handler.event != exact_plan::EventKind::Press || !handler.args.is_empty() {
                return Err("an event handler beyond a parameterless press".into());
            }
            let action = plan.action(handler.action);
            let body = lower(plan, action.body).map_err(|r| format!("an event handler: {r}"))?;
            if !matches!(body.value, Expr::Unit) || body.writes.len() != 1 {
                return Err("an event handler beyond one state assignment".into());
            }
            let mut slots = BTreeSet::new();
            for (id, expr) in &body.writes {
                slots.insert(*id);
                expr.slots(&mut slots);
            }
            self.keep(plan, &slots)?;
            self.handlers.insert(site.0, body.writes);
            marked = true;
        }
        Ok(marked)
    }

    fn keep(&mut self, plan: &Plan, ids: &BTreeSet<u32>) -> Result<(), String> {
        for id in ids {
            let slot = &plan.slots[*id as usize];
            let body = lower(plan, slot.init)?;
            if slot.persist || !matches!(body.value, Expr::Number(_)) || !body.writes.is_empty() {
                return Err("active state needs a numeric literal initializer".into());
            }
            self.slots.insert(*id, body.value);
        }
        Ok(())
    }

    pub fn script(&self) -> String {
        if self.handlers.is_empty() {
            return String::new();
        }
        let written: BTreeSet<_> = self
            .handlers
            .values()
            .flatten()
            .map(|(id, _)| *id)
            .collect();
        let bindings: BTreeMap<_, _> = self
            .bindings
            .iter()
            .filter(|(_, value)| {
                let mut reads = BTreeSet::new();
                value.slots(&mut reads);
                !reads.is_disjoint(&written)
            })
            .collect();
        let mut reached = BTreeSet::new();
        for (id, value) in self.handlers.values().flatten() {
            reached.insert(*id);
            value.slots(&mut reached);
        }
        for value in bindings.values() {
            value.slots(&mut reached);
        }
        let mut js = "<script>(()=>{const r=document.currentScript.parentElement;".to_string();
        for (id, init) in self.slots.iter().filter(|(id, _)| reached.contains(id)) {
            js.push_str(&format!("let s{id}={};", init.js()));
        }
        let nodes: BTreeSet<_> = self
            .handlers
            .keys()
            .chain(bindings.keys().copied())
            .collect();
        for id in nodes {
            js.push_str(&format!(
                "const n{id}=r.querySelector('[data-x=\"{id}\"]');"
            ));
        }
        for (node, writes) in &self.handlers {
            js.push_str(&format!("n{node}.onclick=e=>{{e.stopPropagation();"));
            for (id, value) in writes {
                js.push_str(&format!("s{id}={};", value.js()));
            }
            for (node, value) in &bindings {
                let mut reads = BTreeSet::new();
                value.slots(&mut reads);
                if writes.iter().any(|(id, _)| reads.contains(id)) {
                    js.push_str(&format!("n{node}.firstChild.data={};", value.js()));
                }
            }
            js.push_str("};");
        }
        js.push_str("})();</script>");
        js
    }
}

// Operand boundaries are the plan's declaration; derives share the same walk.
pub(crate) fn reads_state(plan: &Plan, code: exact_plan::Code) -> bool {
    use exact_plan::{bytes::Reader, Opcode, Operand};
    let mut pending = vec![code];
    let mut seen = BTreeSet::new();
    while let Some(code) = pending.pop() {
        if !seen.insert((code.offset, code.len)) {
            continue;
        }
        let mut r = Reader::new(plan.code(code));
        while !r.is_empty() {
            let op = Opcode::from_wire(r.u8().unwrap()).unwrap();
            for operand in op.operands() {
                match operand {
                    Operand::U8 | Operand::Enum(_) => {
                        r.u8().unwrap();
                    }
                    Operand::U16 => {
                        r.u16().unwrap();
                    }
                    Operand::F64 => {
                        r.f64().unwrap();
                    }
                    _ => {
                        let id = r.u32().unwrap();
                        if op == Opcode::LoadSlot && plan.router != Some(exact_plan::SlotsId(id)) {
                            return true;
                        }
                        if op == Opcode::LoadDerive {
                            pending.push(plan.derives[id as usize].body);
                        }
                    }
                }
            }
        }
    }
    false
}
