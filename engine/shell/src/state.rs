use crate::demand::Memo;
use exact_plan::{Plan, Value};
use exact_runner::{
    failure::Failure,
    held::Held,
    instance::{Ids, SiteIndex, Tree, Update},
    runner::Routing,
    vm::{self, Env, Strings},
};

#[derive(Clone, Debug, Default)]
pub(crate) struct Resource {
    pub member: Option<crate::members::Member>,
    pub members: Vec<usize>,
    #[cfg(test)]
    pub seen: Vec<Vec<Value>>,
    pub value: Option<Held>,
    pub args: Option<Vec<Value>>,
    pub answered_args: Option<Vec<Value>>,
    pub placeholder: bool,
    pub gate: bool,
    pub slept: bool,
    pub ticket: Option<u64>,
    pub failed: Option<Failure>,
    pub force: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct State {
    pub initialized: bool,
    pub retheme: bool,
    pub input: Option<crate::InputRecord>,
    pub staged: Vec<exact_engine_api::Work<crate::Capability>>,
    pub slots: Vec<Value>,
    pub commands: Vec<(String, Vec<Value>)>,
    pub mode: u32,
    pub now_ms: f64,
    pub format: exact_runner::runner::FormatLink,
    pub resources: Vec<Resource>,
    pub settling: Option<Vec<bool>>,
    #[cfg(test)]
    pub expose_unsettled: bool,
    pub next_due: Vec<f64>,
    pub refresh_writes: Vec<usize>,
    pub row_writes: Vec<(u32, Value, vm::RowSlots)>,
    pub waiting: Vec<std::collections::VecDeque<(String, Vec<Value>)>>,
    pub concluded: Vec<u64>,
    pub armed: std::collections::BTreeMap<usize, (exact_plan::ActionsId, f64)>,
    pub stalled: std::collections::BTreeMap<usize, exact_runner::runner::QueueBasis>,
    pub pending_mutations: Vec<bool>,
    pub failed_mutations: Vec<Option<Failure>>,
    pub issued: std::collections::BTreeMap<u64, (Target, exact_engine_api::Verdict)>,
    pub reply_epoch: exact_engine_api::reply_authority::ReplyEpoch,
    pub next_ticket: u64,
    pub memo: Memo,
    #[cfg(debug_assertions)]
    pub assignments: std::collections::BTreeMap<u32, u64>,
}
#[derive(Clone, Debug)]
pub(crate) enum Target {
    Resource(usize),
    Mutation(usize, String, u64),
}

impl State {
    pub fn in_flight(&self, m: usize) -> usize {
        self.issued
            .values()
            .filter(|(t, v)| {
                matches!(t, Target::Mutation(n, _, _) if *n == m)
                    && *v == exact_engine_api::Verdict::Queued
            })
            .count()
    }

    pub fn initial(plan: &Plan, format: exact_runner::runner::FormatLink) -> Result<Self, String> {
        let slots = vec![Value::Unit; plan.slots.len()];
        let resources = plan
            .resources
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let value = Value::from_bytes(plan.bytes(r.placeholder_value))
                    .ok()
                    .or_else(|| Value::from_bytes(plan.bytes(r.initial)).ok())
                    .or_else(|| {
                        exact_runner::runner::resource_placeholder(
                            plan,
                            r,
                            &vec![None; plan.resources.len()],
                            plan.resources
                                .iter()
                                .any(|r| r.placeholder.is_some_and(|p| p.0 as usize == i)),
                        )
                    });
                Resource {
                    value: value.map(Held::new),
                    placeholder: true,
                    ..Resource::default()
                }
            })
            .collect();
        let mut state = Self {
            slots,
            format,
            resources,
            next_due: vec![f64::INFINITY; plan.mutations.len()],
            refresh_writes: vec![0; plan.mutations.len()],
            waiting: vec![Default::default(); plan.mutations.len()],
            concluded: vec![0; plan.mutations.len()],
            pending_mutations: vec![false; plan.mutations.len()],
            failed_mutations: vec![None; plan.mutations.len()],
            next_ticket: 1,
            ..Self::default()
        };
        let strings = vm::intern(plan);
        for (i, slot) in plan
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.owner.is_none() && !s.late)
        {
            state.slots[i] = state
                .with_env(plan, &strings, None, |env| {
                    vm::eval(plan.code(slot.init), &env, &[]).map(|o| o.value)
                })
                .map_err(|e| format!("slot initial: {e:?}"))?;
        }
        state.memo.begin();
        Ok(state)
    }
    pub fn with_env<R>(
        &self,
        plan: &Plan,
        strings: &Strings,
        router: Option<&dyn Routing>,
        f: impl FnOnce(Env<'_>) -> R,
    ) -> R {
        let rows = &self.resources;
        let values: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                r.value.clone().filter(|_| {
                    #[cfg(test)]
                    if self.expose_unsettled {
                        return true;
                    }
                    self.settling.as_ref().is_none_or(|s| s[i])
                })
            })
            .collect();
        let pending: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                if self.row(plan, i).each.len == 0 {
                    r.ticket.is_some()
                } else {
                    r.members.iter().any(|&m| rows[m].ticket.is_some())
                }
            })
            .collect();
        let current: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let row = self.row(plan, i);
                if row.each.len != 0 {
                    return r.members.iter().all(|&m| {
                        let r = &rows[m];
                        exact_runner::runner::answer_is_current(
                            r.placeholder,
                            r.slept,
                            r.answered_args.as_deref().unwrap_or_default(),
                            r.args.as_deref().unwrap_or_default(),
                            self.row(plan, m).context as usize,
                        )
                    });
                }
                exact_runner::runner::answer_is_current(
                    r.placeholder,
                    r.slept,
                    r.answered_args.as_deref().unwrap_or_default(),
                    r.args.as_deref().unwrap_or_default(),
                    row.context as usize,
                )
            })
            .collect();
        let failed: Vec<_> = rows
            .iter()
            .map(|r| r.failed.as_ref().and(r.args.clone()))
            .collect();
        let why: Vec<_> = rows.iter().map(|r| r.failed.clone()).collect();
        f(Env {
            demand: Some(&self.memo),
            plan,
            strings,
            router,
            lists: None,
            format: self.format,
            geometry: None,
            slots: &self.slots,
            derives: &[],
            resources: (&values).into(),
            params: &[],
            frames: &[],
            now_ms: self.now_ms,
            pending_resources: (&pending).into(),
            current_resources: (&current).into(),
            failed_resources: (&failed).into(),
            failed_why: (&why).into(),
            pending_mutations: &self.pending_mutations,
            failed_mutations: &self.failed_mutations,
            store_dependent_derives: &[],
            store_dependent_resources: (&[]).into(),
        })
    }
}

/// Prepare an independently owned instance candidate and its atomic kernel batch.
pub(crate) fn prepare_tree(
    state: &State,
    plan: &Plan,
    strings: &Strings,
    router: Option<&dyn Routing>,
    tree: Option<Tree>,
    mut ids: Ids,
) -> Result<(Tree, Ids, Vec<exact_kernel::Op>), String> {
    let sites = SiteIndex::new(plan);
    ids.theme.moved |= state.retheme || ids.theme.window != state.mode;
    ids.theme.window = state.mode;
    state.with_env(plan, strings, router, |env| {
        let mut update = Update::new(env, &sites, &mut ids);
        update.full = true;
        let tree = if let Some(mut tree) = tree {
            tree.update(&mut update)
                .map_err(|e| format!("tree: {e:?}"))?;
            tree
        } else {
            Tree::create(&mut update).map_err(|e| format!("tree: {e:?}"))?
        };
        if state.memo.failed() {
            return Err("a mounted reader loaded a trapping derive".into());
        }
        let ops = std::mem::take(&mut update.ops);
        drop(update);
        Ok((tree, ids, ops))
    })
}
