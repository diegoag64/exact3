//! Entry selection and folding used by the optional evaluator.
use super::{app_source, fixed_lifetime, fold, resource_steps};
use crate::{active, plan as web_plan};
use exact_plan::{builder::PlanBuilder, Opcode, Plan, Stdlib, TypesId, Value};
use exact_runner::{request::Answer, runner::Target, DataError, DataSource, Store};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Refusal {
    pub id: String,
    pub detail: String,
    pub source: Option<String>,
}

impl Refusal {
    pub fn new(id: &str, detail: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            detail: detail.into(),
            source: None,
        }
    }

    pub fn at(mut self, source: &str) -> Self {
        self.source = Some(source.into());
        self
    }
}

/// The app calls whose arguments the publication entry has.
pub struct Entry<'a> {
    plan: &'a Plan,
    known: Vec<bool>,
    name: &'a str,
    names: BTreeSet<&'a str>,
}

impl<'a> Entry<'a> {
    pub fn new(plan: &'a Plan) -> Result<Self, Refusal> {
        let view = web_plan::Plan::new(plan);
        let name = plan
            .sources
            .iter()
            .map(|row| plan.str(row.name))
            .find(|name| app_source(plan, name))
            .ok_or_else(|| {
                Refusal::new("web.rust-bake-plan", "The plan selects no Rust data source")
            })?;
        let known: Vec<_> = plan
            .resources
            .iter()
            .map(|row| app_source(plan, plan.str(row.source)) && known_at_entry(&view, row))
            .collect();
        let names: BTreeSet<_> = plan
            .resources
            .iter()
            .zip(&known)
            .filter(|&(_, &known)| known)
            .map(|(row, _)| plan.str(row.source))
            .collect();
        if names.is_empty() {
            let reason = "Arguments are not known at publication";
            let message = plan
                .resources
                .iter()
                .find(|row| plan.str(row.source) == name)
                .map_or_else(
                    || reason.into(),
                    |row| {
                        crate::list_maximum::without_carrier(
                            plan,
                            row.ty,
                            plan.str(row.name),
                            reason,
                        )
                    },
                );
            return Err(Refusal::new("web.rust-bake-carrier", message).at(name));
        }
        Ok(Self {
            plan,
            known,
            name,
            names,
        })
    }

    pub fn names(&self) -> &BTreeSet<&'a str> {
        &self.names
    }

    /// Ask the entry's initial resources at the same runner seam as the native bake.
    pub fn evaluate(
        &self,
        call: impl FnMut(&[u8]) -> Result<Value, Refusal>,
    ) -> Result<Plan, Refusal> {
        let types = self
            .plan
            .sources
            .iter()
            .filter_map(|row| {
                let source = self.plan.str(row.name);
                self.names.contains(source).then_some((source, row.ty))
            })
            .collect();
        let failure = RefCell::new(None);
        let source = Evaluation {
            plan: self.plan,
            known: &self.known,
            types,
            call,
            answers: BTreeMap::new(),
            refusal: &failure,
        };
        let baked = contract::bake(self.plan.clone(), source);
        if let Some(error) = failure.into_inner() {
            return Err(error);
        }
        baked.map_err(|cause| {
            Refusal::new(
                "web.rust-bake-plan",
                format!("The publication entry cannot settle ({cause})"),
            )
            .at(self.name)
        })
    }

    /// Keep runtime calls in their plan and refuse publication when they need a carrier.
    pub fn fold(&self, baked: Plan) -> Result<Plan, Refusal> {
        let plan = web_plan::Plan::new(self.plan);
        let error = |reason| Refusal::new("web.rust-bake-plan", reason).at(self.name);
        let reads = resource_steps(self.plan).map_err(error)?;
        let refreshing: BTreeSet<_> = reads
            .iter()
            .filter(|step| step.op == Opcode::Refresh)
            .map(|step| step.args[0] as usize)
            .chain(
                plan.mutation_refreshes
                    .iter()
                    .map(|row| row.resource.0 as usize),
            )
            .chain(
                plan.resources
                    .iter()
                    .filter_map(|row| row.placeholder.map(|id| id.0 as usize)),
            )
            .collect();
        let writes: BTreeSet<_> = exact_runner::vm::instructions(&self.plan.code)
            .filter_map(Result::ok)
            .filter(|step| step.op == Opcode::StoreSlot)
            .map(|step| step.args[0] as u32)
            .chain(plan.mutations.iter().map(|row| row.slot.0))
            .collect();
        for (index, (row, &known)) in plan.resources.iter().zip(&self.known).enumerate() {
            let source = plan.str(row.source);
            if app_source(&plan, source)
                && (!known
                    || refreshing.contains(&index)
                    || active::resource_inputs(&plan, row).any(|body| {
                        !active::access(&plan, body, Opcode::LoadSlot).is_disjoint(&writes)
                    }))
            {
                return Err(Refusal::new(
                    "web.rust-bake-carrier",
                    crate::list_maximum::without_carrier(
                        &plan,
                        row.ty,
                        plan.str(row.name),
                        "The source still needs a carrier for runtime arguments or refresh",
                    ),
                )
                .at(source));
            }
        }
        if let Some((source, row)) = exact_runner::vm::instructions(&self.plan.code)
            .filter_map(Result::ok)
            .filter(|step| step.op == Opcode::Send)
            .find_map(|step| {
                let source = plan.str(exact_plan::StrId(step.args[1] as u32));
                app_source(&plan, source).then(|| (source, &plan.mutations[step.args[0] as usize]))
            })
        {
            return Err(Refusal::new(
                "web.rust-bake-carrier",
                crate::list_maximum::without_carrier(
                    &plan,
                    row.ty,
                    plan.str(row.name),
                    "An app mutation needs a runtime carrier",
                ),
            )
            .at(source));
        }
        fold(PlanBuilder::from_plan(baked), &reads, &self.known).map_err(error)
    }
}

fn known_at_entry(plan: &web_plan::Plan, row: &exact_plan::ResourcesRow) -> bool {
    if !fixed_lifetime(row) {
        return false;
    }
    let mut pending: Vec<_> = active::resource_inputs(plan, row).collect();
    let mut slots = BTreeSet::new();
    while !pending.is_empty() {
        for op in active::walk(plan, std::mem::take(&mut pending)) {
            let index = op.args[0] as usize;
            match op.op {
                Opcode::LoadSlot => {
                    let slot = &plan.slots[index];
                    if slot.persist
                        || slot.owner.is_some()
                        || slot.late
                        || plan.router == Some(exact_plan::SlotsId(index as u32))
                    {
                        return false;
                    }
                    if slots.insert(index) {
                        pending.push(slot.init);
                    }
                }
                Opcode::LoadResource
                | Opcode::CurrentResource
                | Opcode::PendingResource
                | Opcode::FailedResource
                | Opcode::FailureResource => {
                    let input = &plan.resources[index];
                    if !fixed_lifetime(input) || !app_source(plan, plan.str(input.source)) {
                        return false;
                    }
                }
                Opcode::LoadDerive if plan.derives[index].owner.is_some() => return false,
                Opcode::LoadParam
                | Opcode::LoadBound
                | Opcode::LoadItem
                | Opcode::LoadIndex
                | Opcode::NativeProps
                | Opcode::PendingMutation
                | Opcode::FailedMutation
                | Opcode::FailureMutation => return false,
                Opcode::Call
                    if matches!(
                        Stdlib::from_wire(index as u8),
                        Some(
                            Stdlib::PerformanceNow
                                | Stdlib::SharedFiles
                                | Stdlib::T
                                | Stdlib::Frame
                                | Stdlib::Measure
                                | Stdlib::RangeFrame
                                | Stdlib::ElementFromPoint
                                | Stdlib::ElementsFromPoint
                                | Stdlib::QuerySelectorAll
                        )
                    ) =>
                {
                    return false
                }
                _ => {}
            }
        }
    }
    true
}

struct Evaluation<'a, F> {
    plan: &'a exact_plan::Plan,
    known: &'a [bool],
    types: BTreeMap<&'a str, TypesId>,
    call: F,
    answers: BTreeMap<Vec<u8>, Value>,
    refusal: &'a RefCell<Option<Refusal>>,
}

impl<F> DataSource for Evaluation<'_, F>
where
    F: FnMut(&[u8]) -> Result<Value, Refusal>,
{
    fn answer_for(
        &mut self,
        target: Target,
        _: &mut Store,
        name: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        if !matches!(target, Target::Resource(index)
            if self.known.get(index) == Some(&true))
        {
            return Err(DataError::Unavailable(format!(
                "{name} has no fixed entry arguments"
            )));
        }
        self.query(name, args).map(Answer::Now)
    }

    fn query(&mut self, name: &str, args: &[Value]) -> Result<Value, DataError> {
        let Some(&ty) = self.types.get(name) else {
            return Err(DataError::Unavailable(format!(
                "{name} has no publication answer"
            )));
        };
        if let Some(error) = &*self.refusal.borrow() {
            return Err(DataError::Unavailable(error.detail.clone()));
        }
        let request = Value::record(vec![Value::str(name), Value::list(args.to_vec())]).to_bytes();
        if let Some(value) = self.answers.get(&request) {
            return Ok(value.clone());
        }
        match (self.call)(&request).and_then(|value| {
            if !value.conforms(self.plan, ty) {
                return Err(Refusal::new(
                    "web.rust-bake-type",
                    exact_runner::conformance_mismatch(self.plan, &value, ty),
                ));
            }
            Ok(value)
        }) {
            Ok(value) => {
                self.answers.insert(request, value.clone());
                Ok(value)
            }
            Err(mut error) => {
                if error.source.is_none() {
                    error.source = Some(name.into());
                }
                let detail = error.detail.clone();
                self.refusal.replace(Some(error));
                Err(DataError::Unavailable(detail))
            }
        }
    }
}
