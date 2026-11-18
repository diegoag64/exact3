//! Only live text dependencies and admitted action bodies enter the activation closure.
#[path = "events.rs"]
pub(crate) mod events;
use crate::lowering::{lower, parameters, Expr};
use crate::plan::Plan;
use exact_kernel::PropId;
use exact_plan::{BindingKind, NodesId};
use std::collections::{BTreeMap, BTreeSet};

type Handler = (u32, bool, Vec<(u32, Expr)>);

#[derive(Default)]
pub(crate) struct Active {
    bindings: BTreeMap<u32, (PropId, Expr)>,
    handlers: BTreeMap<u32, Handler>,
    events: BTreeMap<u32, exact_plan::EventKind>,
    slots: BTreeMap<u32, Expr>,
    empty_text: BTreeSet<u32>,
}

impl Active {
    pub fn node(
        &mut self,
        plan: &Plan,
        site: NodesId,
        anchor: bool,
        empty: bool,
        census: &mut crate::census::Census,
    ) -> Result<bool, String> {
        let node = plan.node(site);
        crate::census::Census::one_handler(node.handlers.len)?;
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
            if binding.kind != BindingKind::Prop
                || !matches!(binding.id, id if id == PropId::Text as u16 || id == PropId::Value as u16 || id == PropId::ImageSource as u16)
            {
                return Err("active binding beyond text, input value or image source".into());
            }
            self.keep(plan, &slots)?;
            if empty && binding.id == PropId::Text as u16 {
                self.empty_text.insert(site.0);
            }
            self.bindings.insert(
                site.0,
                (
                    if binding.id == PropId::Text as u16 {
                        PropId::Text
                    } else if binding.id == PropId::ImageSource as u16 {
                        PropId::ImageSource
                    } else {
                        PropId::Value
                    },
                    body.value,
                ),
            );
            marked = true;
        }
        for id in node.handlers.iter() {
            let key = format!("handler {}", id.0);
            let handler = plan.handler(id);
            if crate::snapshot::navigation(plan, site, anchor) {
                census.record(key, "markup");
                continue;
            }
            let event = events::admit(handler.event)?;
            let input = handler.event == exact_plan::EventKind::Input;
            let action = plan.action(handler.action);
            let args = match (handler.args.len, action.params.len, input) {
                (0, 0, false) => vec![],
                (1, 1, false) => {
                    let body = lower(plan, plan.arg(handler.args.iter().next().unwrap()).expr)
                        .map_err(|r| format!("an event handler argument: {r}"))?;
                    if !body.writes.is_empty() {
                        return Err("an event handler argument writes state".into());
                    }
                    vec![body.value]
                }
                (0, 1, _)
                    if matches!(
                        event.carried,
                        events::Carried::Text | events::Carried::Control | events::Carried::Key
                    ) && plan
                        .type_(plan.param(action.params.iter().next().unwrap()).ty)
                        .kind
                        == exact_plan::TypeKind::String =>
                {
                    vec![Expr::Input]
                }
                _ => return Err("an event handler beyond one scalar parameter".into()),
            };
            let body = parameters(plan, action.body, &args)
                .map_err(|r| format!("an event handler: {r}"))?;
            if !matches!(body.value, Expr::Unit) || body.writes.is_empty() {
                return Err("an event handler needs state assignments".into());
            }
            let mut slots = BTreeSet::new();
            for (id, expr) in &body.writes {
                slots.insert(*id);
                expr.slots(&mut slots);
            }
            self.keep(plan, &slots)?;
            self.events.insert(site.0, handler.event);
            self.handlers.insert(site.0, (id.0, input, body.writes));
            marked = true;
        }
        Ok(marked)
    }

    fn keep(&mut self, plan: &Plan, ids: &BTreeSet<u32>) -> Result<(), String> {
        for id in ids {
            let slot = &plan.slots[*id as usize];
            let body = lower(plan, slot.init)?;
            if slot.persist
                || !matches!(body.value, Expr::Number(_) | Expr::Text(_))
                || !body.writes.is_empty()
            {
                return Err("active state needs a scalar literal initializer".into());
            }
            self.slots.insert(*id, body.value);
        }
        Ok(())
    }

    pub fn script(&self, plan: &Plan, census: &mut crate::census::Census) -> String {
        if self.handlers.is_empty() {
            return String::new();
        }
        let written: BTreeSet<_> = self
            .handlers
            .values()
            .flat_map(|(_, _, writes)| writes)
            .map(|(id, _)| *id)
            .collect();
        let bindings: BTreeMap<_, _> = self
            .bindings
            .iter()
            .filter(|(node, (prop, value))| {
                let mut reads = BTreeSet::new();
                value.slots(&mut reads);
                !reads.is_disjoint(&written)
                    || (*prop == PropId::Value
                        && self.handlers.get(node).is_some_and(|(_, input, _)| *input))
            })
            .collect();
        let mut reached = BTreeSet::new();
        for (id, value) in self.handlers.values().flat_map(|(_, _, writes)| writes) {
            reached.insert(*id);
            value.slots(&mut reached);
        }
        for (_, value) in bindings.values() {
            value.slots(&mut reached);
        }
        let mut js = "<script>(()=>{const r=document.currentScript.parentElement;".to_string();
        if bindings
            .values()
            .any(|(prop, _)| *prop == PropId::ImageSource)
        {
            js.push_str(&crate::projection::props::image_runtime());
        }
        for (id, init) in self.slots.iter().filter(|(id, _)| reached.contains(id)) {
            census.record(format!("slot {id}"), "script");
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
            if self.empty_text.contains(id) {
                js.push_str(&format!("n{id}.append(document.createTextNode(''));"));
            }
        }
        let shared_input = self
            .handlers
            .values()
            .filter(|(_, input, _)| *input)
            .count()
            > 1;
        if shared_input {
            js.push_str("function input(n,run){n.onbeforeinput=()=>{n.ending=false};n.addEventListener('compositionstart',()=>{n.ending=false;n.composing=true});n.addEventListener('compositionend',e=>{n.composing=false;n.oninput(e);n.ending=true});n.oninput=e=>{if(e.isComposing||n.composing)return;e.stopPropagation();run(e)}}");
        }
        js.push_str(&events::runtime(plan, false));
        for (node, (id, input, writes)) in &self.handlers {
            let extended = events::extended(self.events[node]);
            let key = format!("handler {id}");
            if census.drops(&key) {
                continue;
            }
            if extended {
                let row = events::admit(self.events[node]).expect("admitted event");
                let callback = if row.carried == events::Carried::Key {
                    "raw=>{const e={target:{value:raw.key},stopPropagation:()=>raw.stopPropagation()};"
                } else {
                    "e=>{"
                };
                js.push_str(&format!(
                    "attachEvent(n{node},{{{},press:{callback}e.stopPropagation();",
                    events::event_field(self.events[node]).trim_start_matches(',')
                ));
            } else if *input && shared_input {
                js.push_str(&format!("input(n{node},e=>{{"));
            } else if *input {
                js.push_str(&format!("n{node}.onbeforeinput=()=>{{n{node}.ending=false}};n{node}.addEventListener('compositionstart',()=>{{n{node}.ending=false;n{node}.composing=true}});n{node}.addEventListener('compositionend',e=>{{n{node}.composing=false;n{node}.oninput(e);n{node}.ending=true}});n{node}.oninput=e=>{{if(e.isComposing||n{node}.composing)return;e.stopPropagation();"));
            } else {
                js.push_str(&format!("n{node}.onclick=e=>{{e.stopPropagation();"));
            }
            if *input {
                js.push_str(&format!("if(!n{node}.ending){{"));
            }
            let derives: Vec<_> = plan
                .derives
                .iter()
                .filter(|d| plan.type_(d.ty).kind == exact_plan::TypeKind::Number)
                .filter_map(|d| lower(plan, d.body).ok())
                .map(|b| b.value)
                .filter(|e| {
                    let mut reads = BTreeSet::new();
                    e.slots(&mut reads);
                    e.arithmetic() && writes.iter().any(|(id, _)| reads.contains(id))
                })
                .collect();
            let temps: Vec<_> = writes
                .iter()
                .enumerate()
                .map(|(i, (id, _))| {
                    if writes[i + 1..].iter().any(|(next, _)| next == id) {
                        format!("v{id}_{i}")
                    } else {
                        format!("v{id}")
                    }
                })
                .collect();
            let mut values: Vec<_> = writes
                .iter()
                .enumerate()
                .filter(|(_, (id, e))| matches!(self.slots[id], Expr::Number(_)) && e.arithmetic())
                .map(|(i, _)| temps[i].clone())
                .collect();
            values.extend(
                derives
                    .iter()
                    .map(|e| e.js_at(&writes.iter().map(|(id, _)| *id).collect())),
            );
            let checked = !values.is_empty();
            if checked {
                for ((_, value), temp) in writes.iter().zip(&temps) {
                    js.push_str(&format!("const {temp}={};", value.js()));
                }
                let check = if values.len() == 1 {
                    format!("isFinite({})", values[0])
                } else {
                    format!("[{}].every(isFinite)", values.join(","))
                };
                js.push_str(&format!(
                    "if(!{check})return{};",
                    if census.development {
                        " r.exact.verdict='CommitRefused'"
                    } else {
                        ""
                    }
                ));
                if census.development {
                    js.push_str("r.exact.verdict='Accepted';");
                }
            }
            for (id, value) in writes {
                js.push_str(&format!(
                    "s{id}={};",
                    if checked {
                        format!("v{id}")
                    } else {
                        value.js()
                    }
                ));
            }
            if *input {
                js.push_str(&format!("}}n{node}.ending=false;"));
            }
            let target = node;
            for (node, (prop, value)) in &bindings {
                let mut reads = BTreeSet::new();
                value.slots(&mut reads);
                if writes.iter().any(|(id, _)| reads.contains(id))
                    || (*input && *prop == PropId::Value && *node == target)
                {
                    if *prop == PropId::Value {
                        js.push_str(&format!(
                            "if(!n{node}.composing&&n{node}.value!=={})n{node}.value={};",
                            value.js(),
                            value.js()
                        ));
                    } else if *prop == PropId::ImageSource {
                        js.push_str(&format!(
                            "if(n{node}.getAttribute('src')!=={})n{node}.setAttribute('src',$image({}));",
                            value.js(),value.js()
                        ));
                    } else {
                        if *input {
                            js.push_str(&format!("if(n{node}.firstChild.data!=={})", value.js()));
                        }
                        js.push_str(&format!("n{node}.firstChild.data={};", value.js()));
                    }
                    for id in plan.node(NodesId(**node)).bindings.iter() {
                        let binding = plan.binding(id);
                        if binding.kind == BindingKind::Prop && binding.id == *prop as u16 {
                            census.record(format!("binding {}", id.0), "script");
                        }
                    }
                }
            }
            js.push_str(if extended {
                "}});"
            } else if *input && shared_input {
                "});"
            } else {
                "};"
            });
            census.record(key, "script");
        }
        if census.development && crate::resource::guarded(plan, None) {
            js.push_str("r.exact={verdict:'Accepted',deliveries:[],work:[],cancelled:[]};");
        }
        js.push_str("})();</script>");
        js
    }
}

// The plan's decoder supplies operand boundaries and transitive dependencies.
pub(crate) fn walk(
    plan: &Plan,
    mut pending: Vec<exact_plan::Code>,
) -> Vec<exact_runner::vm::Instruction> {
    use exact_plan::{Opcode, Operand};
    let mut seen = BTreeSet::new();
    let mut result = vec![];
    while let Some(code) = pending.pop() {
        if !seen.insert((code.offset, code.len)) {
            continue;
        }
        for i in exact_runner::vm::instructions(plan.code(code)).map(Result::unwrap) {
            if i.op == Opcode::LoadDerive {
                pending.push(plan.derives[i.args[0] as usize].body);
            }
            for (operand, id) in i.op.operands().iter().zip(i.args) {
                if matches!(operand, Operand::Idx("resources")) {
                    pending.extend(resource_inputs(plan, &plan.resources[id as usize]));
                }
            }
            result.push(i);
        }
    }
    result
}
pub(crate) fn access(
    plan: &Plan,
    code: exact_plan::Code,
    wanted: exact_plan::Opcode,
) -> BTreeSet<u32> {
    walk(plan, vec![code])
        .iter()
        .filter(|i| i.op == wanted)
        .map(|i| i.args[0] as u32)
        .collect()
}
pub(crate) fn resource_inputs<'a>(
    plan: &'a Plan,
    r: &'a exact_plan::ResourcesRow,
) -> impl Iterator<Item = exact_plan::Code> + 'a {
    r.args
        .iter()
        .chain(r.gate.iter())
        .chain(r.each.iter())
        .map(|id| plan.arg(id).expr)
}
pub(crate) fn writable<'a>(plan: &'a Plan) -> &'a BTreeSet<u32> {
    plan.facts.writable.get_or_init(|| written(plan))
}
fn written(plan: &Plan) -> BTreeSet<u32> {
    plan.handlers
        .iter()
        .flat_map(|h| {
            access(
                plan,
                plan.action(h.action).body,
                exact_plan::Opcode::StoreSlot,
            )
        })
        .collect()
}
pub(crate) fn depends(plan: &Plan, code: exact_plan::Code) -> bool {
    !access(plan, code, exact_plan::Opcode::LoadSlot).is_disjoint(writable(plan))
}
pub(crate) fn reads_state(plan: &Plan, code: exact_plan::Code) -> bool {
    access(plan, code, exact_plan::Opcode::LoadSlot)
        .into_iter()
        .any(|id| plan.router != Some(exact_plan::SlotsId(id)))
}
