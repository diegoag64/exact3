//! Only live text dependencies and admitted action bodies enter the activation closure.
#[path = "events.rs"]
pub(crate) mod events;
use crate::lowering::{lower, parameters, Expr};
use crate::plan::Plan;
use exact_kernel::{NodeType, PropId};
use exact_plan::{BindingKind, EventKind, HandlersId, NodesId, Opcode, TypeKind, TypesId};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

type Writes = Vec<(u32, Expr)>;

struct Handler {
    event: EventKind,
    writes: Writes,
    checks: Vec<Rc<Expr>>,
    derives: Vec<usize>,
    settle_refusal: bool,
    extended_input: bool,
}

impl Handler {
    fn input(&self) -> bool {
        self.event == EventKind::Input
    }
}

#[derive(Default)]
pub(crate) struct Active {
    bindings: BTreeMap<(u32, PropId), Expr>,
    handlers: BTreeMap<(u32, u32), Handler>,
    slots: BTreeMap<u32, Expr>,
    empty_text: BTreeSet<u32>,
    derive_guards: Option<Vec<(Expr, BTreeSet<u32>)>>,
}

pub(crate) fn numeric(plan: &Plan, ty: TypesId) -> bool {
    let ty = plan.type_(ty);
    ty.kind == TypeKind::Number
        || ty.kind == TypeKind::Option
            && ty
                .elem
                .is_some_and(|elem| plan.type_(elem).kind == TypeKind::Number)
}

fn in_region(plan: &Plan, mut node: exact_plan::NodesRow) -> bool {
    loop {
        if node.arm.is_some() {
            return true;
        }
        let Some(parent) = node.parent else {
            return false;
        };
        node = plan.node(parent);
    }
}

/// A form may stay independent when its turns use only the scalar emitter.
pub(crate) fn form(plan: &Plan) -> bool {
    *plan.facts.direct_form.get_or_init(|| {
        if plan.router.is_some()
            || !plan.handlers.iter().any(|h| {
                h.event == EventKind::Submit
                    && crate::lowering::extended(plan, plan.action(h.action).body)
            })
            || plan
                .regions
                .iter()
                .any(|r| [r.subject, r.key].into_iter().any(|c| reads_state(plan, c)))
            || plan.derives.iter().any(|d| {
                d.owner.is_none()
                    && numeric(plan, d.ty)
                    && !d.unsettled
                    && depends(plan, d.body)
                    && lower(plan, d.body).is_err()
            })
        {
            return false;
        }
        let mut active = Active::default();
        let mut census = crate::census::Census::default();
        for (id, node) in plan.nodes.iter().enumerate() {
            let events = || node.handlers.iter().map(|h| plan.handler(h).event);
            if !events().all(|event| match event {
                EventKind::Press => crate::projection::nodes::plan_element(plan, &node)
                    .is_ok_and(|(tag, _)| tag == "button"),
                EventKind::Input | EventKind::Submit => node.node_type == NodeType::TextInput as u8,
                _ => false,
            }) || node.handlers.len > 1
                && !(node.handlers.len == 2
                    && events().any(|event| event == EventKind::Input)
                    && events().any(|event| event == EventKind::Submit))
            {
                return false;
            }
            let marked = active.node(plan, NodesId(id as u32), false, false, true, &mut census);
            if !census.refusals.is_empty() || marked && in_region(plan, node) {
                return false;
            }
        }
        true
    })
}

impl Active {
    pub fn node(
        &mut self,
        plan: &Plan,
        site: NodesId,
        anchor: bool,
        empty: bool,
        form: bool,
        census: &mut crate::census::Census,
    ) -> bool {
        let node = plan.node(site);
        let owner = format!("node:{}", site.0);
        let mut marked = false;
        for id in node.bindings.iter() {
            let binding = plan.binding(id);
            if crate::projection::props::inert_binding(&binding)
                || crate::projection::props::dataset(&binding)
                || crate::bindings::fixed_length(plan, &binding)
            {
                census.record(format!("binding {}", id.0), "markup");
                continue;
            }
            match self.binding(plan, &binding) {
                Ok(Some((prop, value))) => {
                    if empty && prop == PropId::Text {
                        self.empty_text.insert(site.0);
                    }
                    self.bindings.insert((site.0, prop), value);
                    marked = true;
                }
                Ok(None) => {}
                Err(why) => census.refuse(&owner, why),
            }
        }
        let event_shape = if form {
            Ok(())
        } else {
            crate::census::Census::one_handler(node.handlers.len)
        };
        if let Err(why) = &event_shape {
            census.refuse(&owner, why);
        }
        for id in node.handlers.iter() {
            if crate::snapshot::navigation(plan, site, anchor) {
                census.record(format!("handler {}", id.0), "markup");
                continue;
            }
            match self.handler(plan, id) {
                Ok(handler) if event_shape.is_ok() => {
                    self.handlers.insert((site.0, id.0), handler);
                    marked = true;
                }
                Ok(_) => {}
                Err(why) => census.refuse(&owner, why),
            }
        }
        marked
    }

    fn binding(
        &mut self,
        plan: &Plan,
        binding: &exact_plan::BindingsRow,
    ) -> Result<Option<(PropId, Expr)>, String> {
        // Static expressions are rendered by the runner.
        let body = match lower(plan, binding.expr) {
            Ok(body) => body,
            Err(_) if !reads_state(plan, binding.expr) => return Ok(None),
            Err(why) => return Err(crate::lowering::refusals(plan, binding.expr, why)),
        };
        let mut slots = BTreeSet::new();
        body.value.slots(&mut slots);
        if !body.writes.is_empty() {
            return Err("a binding writes state".into());
        }
        if slots.is_empty() {
            return Ok(None);
        }
        let Some(
            prop @ (PropId::Text
            | PropId::Value
            | PropId::ImageSource
            | PropId::AccessibilityInvalid),
        ) = (binding.kind == BindingKind::Prop)
            .then(|| PropId::from_wire(binding.id))
            .flatten()
        else {
            return Err(
                "active binding beyond text, input value, image source or aria-invalid".into(),
            );
        };
        self.keep(plan, &slots)?;
        Ok(Some((prop, body.value)))
    }

    fn handler(&mut self, plan: &Plan, id: HandlersId) -> Result<Handler, String> {
        let handler = plan.handler(id);
        let event = events::admit(handler.event)?;
        let action = plan.action(handler.action);
        let mut checks = Vec::new();
        let mut numeric_argument = false;
        let args = match (
            handler.args.len,
            action.params.len,
            handler.event == EventKind::Input,
        ) {
            (0, 0, false) => vec![],
            (1, 1, false) => {
                let code = plan.arg(handler.args.iter().next().unwrap()).expr;
                let body = lower(plan, code).map_err(|why| {
                    format!(
                        "an event handler argument: {}",
                        crate::lowering::refusals(plan, code, why)
                    )
                })?;
                if !body.writes.is_empty() {
                    return Err("an event handler argument writes state".into());
                }
                checks.extend(body.checks);
                let param = plan.param(action.params.iter().next().unwrap());
                numeric_argument = !plan.str(param.name).starts_with('@')
                    && numeric(plan, param.ty)
                    && body.value.arithmetic();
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
        let body = parameters(plan, action.body, &args).map_err(|why| {
            format!(
                "an event handler: {}",
                crate::lowering::refusals(plan, action.body, why)
            )
        })?;
        if !matches!(body.value, Expr::Unit) || body.writes.is_empty() {
            return Err("an event handler needs state assignments".into());
        }
        // An unchanged argument stored in a numeric slot is checked with the
        // staged write. Checking it here would also evaluate it twice.
        if numeric_argument
            && !body.writes.iter().any(|(id, value)| {
                *value == args[0]
                    && plan.type_(plan.slots[*id as usize].ty).kind == TypeKind::Number
            })
        {
            checks.push(Rc::new(Expr::Finite(Rc::new(args[0].clone()))));
        }
        let mut slots = BTreeSet::new();
        for (id, expr) in &body.writes {
            slots.insert(*id);
            expr.slots(&mut slots);
        }
        checks.extend(body.checks);
        for check in &checks {
            check.slots(&mut slots);
        }
        let guards = self.derive_guards.get_or_insert_with(|| {
            plan.derives
                .iter()
                .filter(|d| d.owner.is_none() && !d.unsettled && numeric(plan, d.ty))
                .filter_map(|d| lower(plan, d.body).ok())
                .map(|body| body.value)
                .filter(|value| value.arithmetic())
                .map(|value| {
                    let mut reads = BTreeSet::new();
                    value.slots(&mut reads);
                    (value, reads)
                })
                .collect()
        });
        let derives: Vec<_> = guards
            .iter()
            .enumerate()
            .filter(|(_, (_, reads))| body.writes.iter().any(|(id, _)| reads.contains(id)))
            .map(|(id, (_, reads))| {
                slots.extend(reads);
                id
            })
            .collect();
        self.keep(plan, &slots)?;
        let extended_input =
            handler.event == EventKind::Input && crate::lowering::extended(plan, action.body);
        Ok(Handler {
            event: handler.event,
            writes: body.writes,
            settle_refusal: handler.event == EventKind::Input
                && (!checks.is_empty() || !derives.is_empty() || extended_input),
            checks,
            derives,
            extended_input,
        })
    }

    fn keep(&mut self, plan: &Plan, ids: &BTreeSet<u32>) -> Result<(), String> {
        for id in ids {
            let slot = &plan.slots[*id as usize];
            let body = lower(plan, slot.init)?;
            if slot.persist
                || !matches!(body.value, Expr::Number(_) | Expr::Text(_) | Expr::Bool(_))
                || !body.writes.is_empty()
            {
                return Err("active state needs a scalar literal initializer".into());
            }
            self.slots.insert(*id, body.value);
        }
        Ok(())
    }

    pub fn script(
        &self,
        plan: &Plan,
        census: &mut crate::census::Census,
    ) -> Result<String, String> {
        if self.handlers.is_empty() {
            return Ok(String::new());
        }
        let guards = self.derive_guards.as_deref().unwrap_or_default();
        let written: BTreeSet<_> = self
            .handlers
            .values()
            .flat_map(|handler| &handler.writes)
            .map(|(id, _)| *id)
            .collect();
        let inputs: BTreeSet<_> = self
            .handlers
            .iter()
            .filter_map(|((node, _), handler)| handler.input().then_some(*node))
            .collect();
        let bindings: BTreeMap<_, _> = self
            .bindings
            .iter()
            .filter(|((node, prop), value)| {
                let mut reads = BTreeSet::new();
                value.slots(&mut reads);
                !reads.is_disjoint(&written) || (*prop == PropId::Value && inputs.contains(node))
            })
            .collect();
        let mut reached = BTreeSet::new();
        for (id, value) in self.handlers.values().flat_map(|handler| &handler.writes) {
            reached.insert(*id);
            value.slots(&mut reached);
        }
        for handler in self.handlers.values() {
            for check in &handler.checks {
                check.slots(&mut reached);
            }
            for id in &handler.derives {
                reached.extend(&guards[*id].1);
            }
        }
        for value in bindings.values() {
            value.slots(&mut reached);
        }
        let mut helpers = crate::expr::Helpers::default();
        let mut js = "const r=document.currentScript.parentElement;".to_string();
        if bindings
            .keys()
            .any(|(_, prop)| *prop == PropId::ImageSource)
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
            .map(|(node, _)| node)
            .chain(bindings.keys().map(|(node, _)| node))
            .collect();
        for id in nodes {
            js.push_str(&format!(
                "const n{id}=r.querySelector('[data-{}=\"{id}\"]');",
                crate::projection::props::ACTIVE_SITE_WORD
            ));
            if self.empty_text.contains(id) {
                js.push_str(&format!("n{id}.append(document.createTextNode(''));"));
            }
        }
        let shared_input = inputs.len() > 1;
        let compact_form = form(plan);
        let settle_cancel =
            compact_form || self.handlers.values().any(|handler| handler.extended_input);
        if shared_input {
            js.push_str(&crate::control_emission::activate_direct(
                None,
                settle_cancel,
            ));
        }
        if compact_form {
            js.push_str(&events::direct_form_runtime());
        } else {
            js.push_str(&events::runtime(plan, false));
        }
        for ((node, id), handler) in &self.handlers {
            let input = handler.input();
            let writes = &handler.writes;
            let extended = events::extended(handler.event);
            let key = format!("handler {id}");
            if census.drops(&key) {
                continue;
            }
            if extended {
                let row = events::admit(handler.event).expect("admitted event");
                let callback = if row.carried == events::Carried::Key {
                    "raw=>{const e={target:{value:raw.key},stopPropagation:()=>raw.stopPropagation()};"
                } else {
                    "e=>{"
                };
                js.push_str(&format!(
                    "attachEvent(n{node},{{{},press:{callback}e.stopPropagation();",
                    events::event_field(handler.event).trim_start_matches(',')
                ));
            } else if input && shared_input {
                js.push_str(&format!("input(n{node},e=>{{"));
            } else if input {
                js.push_str(&crate::control_emission::activate_direct(
                    Some(*node),
                    settle_cancel,
                ));
            } else {
                js.push_str(&format!("n{node}.onclick=e=>{{e.stopPropagation();"));
            }
            let repair = input
                .then(|| bindings.get(&(*node, PropId::Value)))
                .flatten()
                .map(|value| crate::control_emission::binding_changed(*node, &value.js()));
            if input && settle_cancel {
                let value = crate::control_emission::VALUE;
                let repair = repair.as_deref().unwrap_or_default();
                js.push_str(&format!(
                    "if(e.type==='compositionend'&&e.data===''&&n{node}.{value}===n{node}.beforeComposition){{{repair}return;}}"
                ));
            }
            if input {
                js.push_str(&format!("if(!n{node}.ending){{"));
            }
            let derives = || handler.derives.iter().map(|id| &guards[*id].0);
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
            values.extend(derives().map(|e| e.js_at(&writes.iter().map(|(id, _)| *id).collect())));
            let checked = !values.is_empty();
            let mut earlier = BTreeSet::new();
            let needs_snapshot = writes.iter().any(|(id, value)| {
                let mut reads = BTreeSet::new();
                value.slots(&mut reads);
                let depends = !reads.is_disjoint(&earlier);
                if !matches!(value, Expr::Slot(slot) if slot == id) {
                    earlier.insert(*id);
                }
                depends
            });
            let staged = checked || needs_snapshot;
            for value in writes.iter().map(|(_, value)| value).chain(derives()) {
                value.helpers(&mut helpers);
            }
            let refusal = || {
                let verdict = if census.development {
                    " r.exact.verdict='CommitRefused'"
                } else {
                    ""
                };
                if let Some(repair) = repair.as_ref().filter(|_| handler.settle_refusal) {
                    format!("{{n{node}.ending=false;{repair}return{verdict};}}")
                } else {
                    format!("return{verdict};")
                }
            };
            for check in &handler.checks {
                check.helpers(&mut helpers);
                js.push_str(&format!("if(!{}){}", check.js(), refusal()));
            }
            if staged {
                for ((_, value), temp) in writes.iter().zip(&temps) {
                    js.push_str(&format!("const {temp}={};", value.js()));
                }
            }
            if checked {
                let check = if values.len() == 1 {
                    format!("isFinite({})", values[0])
                } else {
                    format!("[{}].every(isFinite)", values.join(","))
                };
                js.push_str(&format!("if(!{check}){}", refusal()));
                if census.development {
                    js.push_str("r.exact.verdict='Accepted';");
                }
            }
            for (id, value) in writes {
                js.push_str(&format!(
                    "s{id}={};",
                    if staged { format!("v{id}") } else { value.js() }
                ));
            }
            if input {
                js.push_str(&format!("}}n{node}.ending=false;"));
            }
            let target = node;
            for ((node, prop), value) in &bindings {
                let mut reads = BTreeSet::new();
                value.slots(&mut reads);
                if writes.iter().any(|(id, _)| reads.contains(id))
                    || (input && *prop == PropId::Value && node == target)
                {
                    value.helpers(&mut helpers);
                    if *prop == PropId::Value {
                        js.push_str(&crate::control_emission::binding_changed(
                            *node,
                            &value.js(),
                        ));
                    } else if *prop == PropId::ImageSource {
                        js.push_str(&format!(
                            "if(n{node}.getAttribute('src')!=={})n{node}.setAttribute('src',$image({}));",
                            value.js(),value.js()
                        ));
                    } else if *prop == PropId::AccessibilityInvalid {
                        let crate::projection::props::Disposition::Attribute(name, _, _) =
                            crate::projection::props::disposition(*prop)
                        else {
                            unreachable!("aria-invalid is an attribute");
                        };
                        let text = format!("String({})", value.js());
                        js.push_str(&format!(
                            "{{const value={text};if(n{node}.getAttribute('{name}')!==value)n{node}.setAttribute('{name}',value);}}"
                        ));
                    } else if compact_form {
                        js.push_str(&format!(
                            "{{const text={};if(n{node}.firstChild.data!==text)n{node}.firstChild.data=text;}}",
                            value.js()
                        ));
                    } else {
                        if input {
                            js.push_str(&format!("if(n{node}.firstChild.data!=={})", value.js()));
                        }
                        js.push_str(&format!("n{node}.firstChild.data={};", value.js()));
                    }
                    for id in plan.node(NodesId(*node)).bindings.iter() {
                        let binding = plan.binding(id);
                        if binding.kind == BindingKind::Prop && binding.id == *prop as u16 {
                            census.record(format!("binding {}", id.0), "script");
                        }
                    }
                }
            }
            js.push_str(if extended {
                "}});"
            } else if input && shared_input {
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
        Ok(crate::expr::SCRIPT_START.to_string()
            + &helpers.definitions(census.development, false)?
            + &js)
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
pub(crate) fn handler_codes<'a>(
    plan: &'a Plan,
    handler: &'a exact_plan::HandlersRow,
) -> impl Iterator<Item = exact_plan::Code> + 'a {
    std::iter::once(plan.action(handler.action).body)
        .chain(handler.args.iter().map(|id| plan.arg(id).expr))
}
pub(crate) fn reached(plan: &Plan) -> Vec<u32> {
    let mut reached = writable(plan).clone();
    reached.extend(plan.mutations.iter().map(|m| m.slot.0));
    let mut codes = plan
        .view_bindings()
        .filter(|b| !crate::projection::props::inert_binding(b))
        .map(|b| b.expr)
        .collect::<Vec<_>>();
    codes.extend(plan.regions.iter().flat_map(|r| [r.subject, r.key]));
    codes.extend(
        plan.view_nodes()
            .flat_map(|(_, n)| crate::drawing::codes(plan, &n)),
    );
    codes.extend(
        plan.derives
            .iter()
            .filter(|d| d.owner.is_none())
            .map(|d| d.body),
    );
    for r in &plan.resources {
        codes.extend(resource_inputs(plan, r));
    }
    codes.extend(plan.view_handlers().flat_map(|h| handler_codes(plan, h)));
    reached.extend(
        plan.timers
            .iter()
            .flat_map(|t| access(plan, plan.action(t.action).body, Opcode::StoreSlot)),
    );
    codes.extend(
        plan.timers
            .iter()
            .flat_map(|t| [t.gate, t.key, plan.action(t.action).body]),
    );
    for code in codes {
        reached.extend(access(plan, code, Opcode::LoadSlot));
    }
    loop {
        let before = reached.len();
        for id in reached.clone() {
            reached.extend(access(plan, plan.slots[id as usize].init, Opcode::LoadSlot));
        }
        if reached.len() == before {
            break;
        }
    }
    reached
        .into_iter()
        .filter(|id| plan.router != Some(exact_plan::SlotsId(*id)))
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
    plan.view_handlers()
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

#[cfg(test)]
#[path = "../tests/support/standalone-generated.rs"]
mod generated;
