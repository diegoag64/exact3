//! Only live text dependencies and admitted action bodies enter the activation closure.
#[path = "events.rs"]
pub(crate) mod events;
use crate::lowering::{lower, parameters, Expr, Stage};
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
    argument: Option<Argument>,
    staging: Vec<Stage>,
    temporaries: Vec<usize>,
    derives: Vec<usize>,
}

struct Argument {
    value: Expr,
    staging: Vec<Stage>,
    name: Option<String>,
}

struct DeriveGuard {
    id: usize,
    value: Expr,
    staging: Vec<Stage>,
    reads: BTreeSet<u32>,
    numeric: bool,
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
    derive_guards: Option<Vec<DeriveGuard>>,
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
            || crate::derive::needs_transaction(plan)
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
        let mut argument = None;
        let uses = || {
            crate::active::walk(plan, vec![action.body])
                .iter()
                .filter(|i| i.op == Opcode::LoadParam && i.args[0] == 0)
                .count()
        };
        let args = match (
            handler.args.len,
            action.params.len,
            handler.event == EventKind::Input,
        ) {
            (0, 0, false) => vec![],
            (1, 1, false) => {
                let code = plan.arg(handler.args.iter().next().unwrap()).expr;
                let body = parameters(plan, code, &[]).map_err(|why| {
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
                let name = plan.str(param.name);
                let name = (!name.starts_with('@')
                    && numeric(plan, param.ty)
                    && body.value.arithmetic()
                    && !body.value.finite_by_construction())
                .then(|| name.to_owned());
                if !body.staging.is_empty() || name.is_some() || uses() > 1 {
                    let value = body.value;
                    let captured = Expr::Parameter(Rc::new(value.clone()), name.is_some());
                    argument = Some(Argument {
                        value,
                        staging: body.staging,
                        name,
                    });
                    vec![captured]
                } else {
                    vec![body.value]
                }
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
                if uses() > 1 {
                    argument = Some(Argument {
                        value: Expr::Input,
                        staging: Vec::new(),
                        name: None,
                    });
                    vec![Expr::Parameter(Rc::new(Expr::Input), false)]
                } else {
                    vec![Expr::Input]
                }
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
        let mut slots = BTreeSet::new();
        for (id, expr) in &body.writes {
            slots.insert(*id);
            expr.slots(&mut slots);
        }
        checks.extend(body.checks);
        if let Some(argument) = &argument {
            argument.value.slots(&mut slots);
            for stage in &argument.staging {
                stage.dependencies(&mut slots);
            }
        }
        for stage in &body.staging {
            stage.dependencies(&mut slots);
        }
        for check in &checks {
            check.slots(&mut slots);
        }
        let guards = self.derive_guards.get_or_insert_with(|| {
            plan.derives
                .iter()
                .enumerate()
                .filter(|(_, d)| d.owner.is_none() && !d.unsettled)
                .filter_map(|(id, d)| {
                    let body = parameters(plan, d.body, &[]).ok()?;
                    let numeric = numeric(plan, d.ty) && body.value.arithmetic();
                    if !numeric && body.temporaries.is_empty() {
                        return None;
                    }
                    let mut reads = BTreeSet::new();
                    body.value.slots(&mut reads);
                    for stage in &body.staging {
                        stage.dependencies(&mut reads);
                    }
                    Some(DeriveGuard {
                        id,
                        value: body.value,
                        staging: body.staging,
                        reads,
                        numeric,
                    })
                })
                .collect()
        });
        let derives: Vec<_> = guards
            .iter()
            .enumerate()
            .filter(|(_, guard)| body.writes.iter().any(|(id, _)| guard.reads.contains(id)))
            .map(|(id, guard)| {
                slots.extend(&guard.reads);
                id
            })
            .collect();
        self.keep(plan, &slots)?;
        Ok(Handler {
            event: handler.event,
            writes: body.writes,
            checks,
            argument,
            staging: body.staging,
            temporaries: body.temporaries,
            derives,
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
        let computed_changes: BTreeSet<_> = self
            .handlers
            .iter()
            .filter_map(|((site, _), handler)| {
                let value = bindings.get(&(*site, PropId::Value))?;
                (handler.event == EventKind::Change
                    && plan.node(NodesId(*site)).node_type == NodeType::TextInput as u8
                    && !matches!(value, Expr::Slot(_)))
                .then_some(*site)
            })
            .collect();
        let mut reached = BTreeSet::new();
        for (id, value) in self.handlers.values().flat_map(|handler| &handler.writes) {
            reached.insert(*id);
            value.slots(&mut reached);
        }
        for handler in self.handlers.values() {
            if let Some(argument) = &handler.argument {
                argument.value.slots(&mut reached);
                for stage in &argument.staging {
                    stage.dependencies(&mut reached);
                }
            }
            for check in &handler.checks {
                check.slots(&mut reached);
            }
            for stage in &handler.staging {
                stage.dependencies(&mut reached);
            }
            for id in &handler.derives {
                reached.extend(&guards[*id].reads);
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
            if computed_changes.contains(id) {
                js.push_str(&format!("n{id}.model=n{id}.defaultValue;"));
            }
        }
        let shared_input = inputs.len() > 1;
        let compact_form = form(plan);
        if shared_input {
            js.push_str(&crate::control_emission::activate_direct(None));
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
                js.push_str(&crate::control_emission::activate_direct(Some(*node)));
            } else {
                js.push_str(&format!("n{node}.onclick=e=>{{e.stopPropagation();"));
            }
            let repair = input
                .then(|| bindings.get(&(*node, PropId::Value)))
                .flatten()
                .map(|value| crate::control_emission::binding_changed(*node, &value.js()));
            if input {
                let value = crate::control_emission::VALUE;
                let repair = repair.as_deref().unwrap_or_default();
                js.push_str(&format!(
                    "if(e.type==='compositionend'&&e.data===''&&n{node}.{value}===n{node}.beforeComposition){{{repair}return;}}"
                ));
            }
            if input {
                js.push_str(&format!("if(!n{node}.ending){{"));
            }
            let derives = || handler.derives.iter().map(|id| &guards[*id]);
            let proposed = writes.iter().map(|(id, _)| *id).collect();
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
            let finite_writes = writes.iter().zip(&temps).filter(|((id, value), _)| {
                matches!(self.slots[id], Expr::Number(_)) && value.arithmetic()
            });
            let guarded = finite_writes.clone().next().is_some() || !handler.derives.is_empty();
            let named_checks = finite_writes
                .clone()
                .any(|((_, value), _)| !value.finite_by_construction())
                || derives().any(|guard| {
                    !guard.staging.is_empty() || !guard.value.finite_by_construction()
                });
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
            let trapping = named_checks
                || !handler.temporaries.is_empty()
                || handler
                    .argument
                    .as_ref()
                    .is_some_and(|arg| arg.name.is_some() || !arg.staging.is_empty());
            let staged = needs_snapshot || trapping || guarded;
            for value in writes
                .iter()
                .map(|(_, value)| value)
                .chain(derives().map(|guard| &guard.value))
            {
                value.helpers(&mut helpers);
            }
            let refusal = || {
                let verdict = if census.development {
                    " r.exact.verdict='CommitRefused'"
                } else {
                    ""
                };
                if let Some(repair) = repair.as_ref() {
                    format!("{{n{node}.ending=false;{repair}return{verdict};}}")
                } else {
                    format!("return{verdict};")
                }
            };
            for check in &handler.checks {
                check.helpers(&mut helpers);
                js.push_str(&format!("if(!{}){}", check.js(), refusal()));
            }
            if trapping {
                js.push_str("try{");
            }
            let finite = |helpers: &mut crate::expr::Helpers, value: &str, name: &str| {
                *helpers = helpers.with(crate::expr::Helper::Finite);
                format!("finite({value},{});", crate::resource::quote(name))
            };
            if let Some(argument) = &handler.argument {
                for stage in &argument.staging {
                    stage.emit(&mut js, &mut helpers, &[], &[], &BTreeSet::new());
                }
                argument.value.helpers(&mut helpers);
                js.push_str(&format!("var p0={};", argument.value.js()));
                if let Some(name) = &argument.name {
                    js.push_str(&finite(&mut helpers, "p0", name));
                }
            }
            if trapping && !handler.staging.is_empty() {
                for stage in &handler.staging {
                    stage.emit(&mut js, &mut helpers, writes, &temps, &BTreeSet::new());
                }
            } else if staged {
                for ((_, value), temp) in writes.iter().zip(&temps) {
                    js.push_str(&format!("const {temp}={};", value.js()));
                }
            }
            if guarded && !trapping {
                let values = finite_writes
                    .map(|(_, temp)| temp.clone())
                    .chain(derives().map(|guard| guard.value.js_at(&proposed)))
                    .collect::<Vec<_>>();
                let check = if values.len() == 1 {
                    format!("isFinite({})", values[0])
                } else {
                    format!("[{}].every(isFinite)", values.join(","))
                };
                js.push_str(&format!("if(!{check}){}", refusal()));
            } else if trapping {
                for ((id, _), temp) in finite_writes {
                    js.push_str(&finite(
                        &mut helpers,
                        temp,
                        plan.str(plan.slots[*id as usize].name),
                    ));
                }
                for guard in derives() {
                    let id = guard.id;
                    if !guard.staging.is_empty() {
                        js.push_str(&format!("function d{id}(){{"));
                        for stage in &guard.staging {
                            stage.emit(&mut js, &mut helpers, &[], &[], &proposed);
                        }
                    }
                    if guard.numeric {
                        js.push_str(&finite(
                            &mut helpers,
                            &guard.value.js_at(&proposed),
                            plan.str(plan.derives[id].name),
                        ));
                    }
                    if !guard.staging.is_empty() {
                        js.push_str(&format!("}}d{id}();"));
                    }
                }
            }
            if trapping && census.development {
                js.push_str("r.exact.verdict='Accepted';");
            }
            for (id, value) in writes {
                js.push_str(&format!(
                    "s{id}={};",
                    if staged { format!("v{id}") } else { value.js() }
                ));
            }
            if trapping {
                js.push_str(&format!(
                    "}}catch(error){{if(error.message!=='StringTooLong'&&!error.message.startsWith('NonFiniteValue '))throw error;{}}}",
                    refusal()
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
                        let value = value.js();
                        let write = if computed_changes.contains(node) {
                            crate::control_emission::computed_change_binding(
                                *node,
                                &value,
                                node == target && handler.event == EventKind::Change,
                            )
                        } else {
                            crate::control_emission::binding_changed(*node, &value)
                        };
                        js.push_str(&write);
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
