//! Sensitive controls and build-time value dependencies (LLP 1172.007.000 D5).
use crate::{plan::Plan, projection::props};
use exact_kernel::{NodeType, PropId};
use exact_plan::{Code, Opcode, RegionKind, Stdlib};
use exact_runner::vm::instructions;
use std::cell::OnceCell;

pub(crate) fn indices(
    plan: &Plan,
    reached: &[u32],
    cached: &Excluded,
) -> Result<Vec<usize>, String> {
    let slots = cached.get_or_init(|| excluded(plan));
    let slots = slots.as_ref().map_err(Clone::clone)?;
    Ok(reached
        .iter()
        .enumerate()
        .filter_map(|(index, &slot)| {
            slots
                .get(slot as usize)
                .copied()
                .unwrap_or(false)
                .then_some(index)
        })
        .collect())
}

pub(crate) type Excluded = OnceCell<Result<Vec<bool>, String>>;

pub(crate) fn first_sensitive_field(plan: &Plan) -> Option<usize> {
    // Classification may lower expressions, but it must not select page helpers.
    let probe = Plan::new(plan);
    probe
        .nodes
        .iter()
        .enumerate()
        .find_map(|(site, node)| sensitive(&probe, site, &node).then_some(site))
}

fn sensitive(plan: &Plan, site: usize, node: &exact_plan::NodesRow) -> bool {
    let could_be_input = if node.node_type == NodeType::TextInput as u8 {
        true
    } else {
        match crate::projection::nodes::plan_element(plan, node) {
            Ok((tag, _)) if tag == "select" => false,
            Ok((tag, _)) if tag != "input" => return false,
            _ => true,
        }
    };
    let property = |id, test: fn(&str) -> bool| {
        props::binding(plan, site, id).is_some_and(|binding| {
            let mut scope = props::site_scope(plan, node.parent, node.arm);
            scope.finite_items = true;
            crate::expr::finite(
                plan,
                binding.expr,
                &scope,
                &mut |value| match value.as_str() {
                    Some(value) if !test(value) => Ok(String::new()),
                    _ => Err("field can be sensitive".into()),
                },
            )
            .is_err()
        })
    };
    if could_be_input && property(PropId::Type, |value| value.eq_ignore_ascii_case("password")) {
        return true;
    }
    // HTML autofill processing step 8 falls back to the default for a token
    // list ending in off. Excluding it here also covers ambiguous lists.
    // Step 15 records webauthn as a credential type and keeps the preceding
    // autofill field, so username webauthn leaves the username text ordinary.
    property(PropId::Autocomplete, |value| {
        value.split_ascii_whitespace().any(|token| {
            let token = token.to_ascii_lowercase();
            token.starts_with("cc-")
                || matches!(
                    token.as_str(),
                    "off"
                        | "one-time-code"
                        | "current-password"
                        | "new-password"
                        | "transaction-currency"
                        | "transaction-amount"
                )
        })
    })
}

fn excluded(plan: &Plan) -> Result<Vec<bool>, String> {
    let probe = Plan::new(plan);
    let mut private = vec![false; plan.actions.len()];
    for (site, node) in plan.nodes.iter().enumerate() {
        if !node.handlers.is_empty() && sensitive(&probe, site, &node) {
            for handler in node.handlers.iter() {
                private[plan.handler(handler).action.0 as usize] = true;
            }
        }
    }
    if !private.iter().any(|&value| value) {
        return Ok(Vec::new());
    }

    let mut graph = Graph::new(plan);
    for (id, slot) in plan.slots.iter().enumerate() {
        let value = graph.code(plan, slot.init, 0, graph.scope(slot.owner))?;
        graph.edge(value, id);
    }
    for (id, action) in plan.actions.iter().enumerate() {
        let (params, frame) = graph.actions[id];
        if private[id] {
            for write in action.writes.iter() {
                graph.edge(graph.secret, plan.write(write).slot.0 as usize);
            }
            for i in 0..action.params.len as usize {
                graph.edge(graph.secret, params + i);
            }
        }
        graph.code(plan, action.body, params, frame)?;
    }
    for (id, derive) in plan.derives.iter().enumerate() {
        let value = graph.code(plan, derive.body, 0, graph.scope(derive.owner))?;
        graph.edge(value, graph.derives + id);
    }
    for (id, resource) in plan.resources.iter().enumerate() {
        for code in crate::active::resource_inputs(plan, resource) {
            let value = graph.code(plan, code, 0, graph.clean)?;
            graph.edge(value, graph.resources + id);
        }
    }
    for region in &plan.regions {
        let outer = graph.scope(region.arm);
        let bound = if region.kind != RegionKind::When {
            graph.code(plan, region.subject, 0, outer)?
        } else {
            graph.clean
        };
        for (i, arm) in region.arms.iter().enumerate() {
            let scope = graph.scope(Some(arm));
            graph.edge(outer, scope);
            if i == 0 {
                graph.edge(bound, scope);
            }
        }
    }
    for node in plan.nodes.iter() {
        let scope = graph.scope(node.arm);
        for handler in node.handlers.iter().map(|id| plan.handler(id)) {
            let (params, frame) = graph.actions[handler.action.0 as usize];
            for (i, arg) in handler.args.iter().enumerate() {
                let value = graph.code(plan, plan.arg(arg).expr, 0, scope)?;
                graph.edge(value, params + i);
            }
            graph.edge(scope, frame);
        }
    }
    for mutation in &plan.mutations {
        if let Some(action) = mutation.then {
            let (params, frame) = graph.actions[action.0 as usize];
            let slot = mutation.slot.0 as usize;
            graph.edge(slot, frame);
            if plan.action(action).params.len != 0 {
                graph.edge(slot, params);
            }
        }
    }
    Ok(graph.close(plan.slots.len()))
}

// A vertex names a value. Sharing intermediate vertices keeps each operand,
// including each reference to a derive or a local, to one edge per use.
struct Graph {
    edges: Vec<Vec<usize>>,
    clean: usize,
    secret: usize,
    derives: usize,
    resources: usize,
    arms: usize,
    actions: Vec<(usize, usize)>,
}

struct Branch {
    end: usize,
    base: usize,
    callbacks: usize,
    locals: usize,
    last_local: Option<usize>,
    tested: usize,
    otherwise: Option<usize>,
    yes: Option<usize>,
    outer: usize,
}

impl Graph {
    fn new(plan: &Plan) -> Self {
        let derives = plan.slots.len();
        let resources = derives + plan.derives.len();
        let arms = resources + plan.resources.len();
        let clean = arms + plan.arms.len();
        let secret = clean + 1;
        let mut next = secret + 1;
        let actions = plan
            .actions
            .iter()
            .map(|action| {
                let params = next;
                let frame = params + action.params.len as usize;
                next = frame + 1;
                (params, frame)
            })
            .collect();
        Self {
            edges: vec![Vec::new(); next],
            clean,
            secret,
            derives,
            resources,
            arms,
            actions,
        }
    }

    fn scope(&self, arm: Option<exact_plan::ArmsId>) -> usize {
        arm.map_or(self.clean, |id| self.arms + id.0 as usize)
    }

    fn edge(&mut self, read: usize, write: usize) {
        if read != self.clean {
            self.edges[read].push(write);
        }
    }

    fn value(&mut self, inputs: impl IntoIterator<Item = usize>) -> usize {
        let vertex = self.edges.len();
        self.edges.push(Vec::new());
        for input in inputs {
            self.edge(input, vertex);
        }
        vertex
    }

    fn close(self, slots: usize) -> Vec<bool> {
        let mut marked = vec![false; self.edges.len()];
        marked[self.secret] = true;
        let mut pending = vec![self.secret];
        while let Some(read) = pending.pop() {
            for &write in &self.edges[read] {
                if !marked[write] {
                    marked[write] = true;
                    pending.push(write);
                }
            }
        }
        marked.truncate(slots);
        marked
    }

    fn code(
        &mut self,
        plan: &Plan,
        code: Code,
        params: usize,
        frame: usize,
    ) -> Result<usize, String> {
        use Opcode::*;
        let mut stack = Vec::new();
        let mut locals = Vec::new();
        let mut branches: Vec<Branch> = Vec::new();
        let mut callbacks = Vec::new();
        let mut control = self.clean;
        let shape = || "visit writes need a structured expression stack".to_string();
        let pop = |stack: &mut Vec<usize>| stack.pop().ok_or_else(shape);
        for instruction in instructions(plan.code(code)) {
            let op = instruction
                .map_err(|error| format!("visit writes need valid plan code: {error:?}"))?;
            loop {
                if branches.last().is_some_and(|branch| {
                    branch.end == op.pc && branch.callbacks == callbacks.len()
                }) {
                    let branch = branches.pop().unwrap();
                    if let std::option::Option::Some(yes) = branch.yes {
                        let no = pop(&mut stack)?;
                        stack.push(self.value([branch.tested, yes, no]));
                    }
                    control = branch.outer;
                } else if callbacks.last().is_some_and(|&(end, _)| end == op.pc) {
                    let (_, list) = callbacks.pop().unwrap();
                    let body = pop(&mut stack)?;
                    locals.truncate(locals.len().checked_sub(2).ok_or_else(shape)?);
                    stack.push(self.value([list, body]));
                } else {
                    break;
                }
            }
            let id = op.args[0] as usize;
            let arity = match op.op {
                Number | Bool | Str | None | Unit => {
                    stack.push(self.clean);
                    continue;
                }
                LoadSlot => {
                    stack.push(id);
                    continue;
                }
                LoadDerive => {
                    stack.push(self.derives + id);
                    continue;
                }
                LoadResource | PendingResource | FailedResource | FailureResource
                | CurrentResource => {
                    stack.push(self.resources + id);
                    continue;
                }
                LoadParam => {
                    stack.push(params + id);
                    continue;
                }
                LoadItem | LoadIndex | LoadBound => {
                    stack.push(frame);
                    continue;
                }
                PendingMutation | FailedMutation | FailureMutation => {
                    stack.push(plan.mutations[id].slot.0 as usize);
                    continue;
                }
                LoadLocal => {
                    stack.push(*locals.get(id).ok_or_else(shape)?);
                    continue;
                }
                BindLocal => {
                    locals.push(pop(&mut stack)?);
                    continue;
                }
                DropLocal => {
                    pop(&mut locals)?;
                    continue;
                }
                Pop => {
                    pop(&mut stack)?;
                    continue;
                }
                Return | Refresh => continue,
                Some | Unwrap | Field | Neg | Not => 1,
                Add | Sub | Mul | Div | Rem | Eq | Ne | Lt | Le | Gt | Ge | Concat => 2,
                Call => Stdlib::from_wire(id as u8).ok_or_else(shape)?.arity(),
                Record => plan.types[id].fields.len as usize,
                List => id,
                NativeProps => id * 2,
                Command => {
                    stack.truncate(
                        stack
                            .len()
                            .checked_sub(op.args[1] as usize)
                            .ok_or_else(shape)?,
                    );
                    continue;
                }
                StoreSlot | Send => {
                    let (slot, arity) = if op.op == StoreSlot {
                        (id, 1)
                    } else {
                        (plan.mutations[id].slot.0 as usize, op.args[2] as usize)
                    };
                    for _ in 0..arity {
                        self.edge(pop(&mut stack)?, slot);
                    }
                    self.edge(control, slot);
                    continue;
                }
                JumpIfFalse | JumpIfNone => {
                    let tested = pop(&mut stack)?;
                    let otherwise = (op.op == JumpIfNone).then_some(tested);
                    branches.push(Branch {
                        end: usize::MAX,
                        base: stack.len(),
                        callbacks: callbacks.len(),
                        locals: locals.len(),
                        last_local: locals.last().copied(),
                        tested,
                        otherwise,
                        yes: std::option::Option::None,
                        outer: control,
                    });
                    control = self.value([control, tested]);
                    stack.extend(otherwise);
                    continue;
                }
                Jump => {
                    let branch = branches.last_mut().ok_or_else(shape)?;
                    branch.end = id;
                    match stack.len().checked_sub(branch.base) {
                        std::option::Option::Some(0) => {}
                        std::option::Option::Some(1) => {
                            branch.yes = std::option::Option::Some(pop(&mut stack)?)
                        }
                        _ => return Err(shape()),
                    }
                    stack.extend(branch.otherwise);
                    // Short circuit drops its saved left operand in each arm.
                    match branch.locals.checked_sub(locals.len()) {
                        std::option::Option::Some(0) => {}
                        std::option::Option::Some(1) => locals.extend(branch.last_local),
                        _ => return Err(shape()),
                    }
                    continue;
                }
                Map | Filter => {
                    let list = pop(&mut stack)?;
                    callbacks.push((id, list));
                    locals.extend([list, list]);
                    continue;
                }
            };
            let start = stack.len().checked_sub(arity).ok_or_else(shape)?;
            let value = self.value(stack.drain(start..));
            stack.push(value);
        }
        if !callbacks.is_empty() || !branches.is_empty() || stack.len() > 1 {
            return Err(shape());
        }
        Ok(stack.pop().unwrap_or(self.clean))
    }
}

#[cfg(test)]
#[path = "visit_writes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/routes/sensitive_fields.rs"]
mod sensitive_fields;
