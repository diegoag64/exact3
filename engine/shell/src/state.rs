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
    pub waiting: Vec<std::collections::VecDeque<(String, Vec<Value>)>>,
    pub concluded: Vec<u64>,
    pub armed: std::collections::BTreeMap<usize, exact_plan::ActionsId>,
    pub pending_mutations: Vec<bool>,
    pub failed_mutations: Vec<Option<Failure>>,
    pub issued: std::collections::BTreeMap<u64, (Target, exact_engine_api::Verdict)>,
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
            waiting: vec![Default::default(); plan.mutations.len()],
            concluded: vec![0; plan.mutations.len()],
            pending_mutations: vec![false; plan.mutations.len()],
            failed_mutations: vec![None; plan.mutations.len()],
            next_ticket: 1,
            ..Self::default()
        };
        let strings = vm::intern(plan);
        for (i, slot) in plan.slots.iter().enumerate() {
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
        let pending: Vec<_> = rows.iter().map(|r| r.ticket.is_some()).collect();
        let current: Vec<_> = rows
            .iter()
            .zip(&plan.resources)
            .map(|(r, row)| {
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

/// Preparation creates the entire instance tree and kernel.
pub(crate) fn prepare_tree(
    state: &State,
    plan: &Plan,
    strings: &Strings,
    router: Option<&dyn Routing>,
    views: &mut crate::views::Views,
    platform: Option<std::rc::Rc<dyn exact_engine_api::Platform>>,
    viewport: exact_engine_api::Viewport,
) -> Result<(Tree, exact_kernel::Kernel, Ids, Vec<exact_kernel::Op>), String> {
    let sites = SiteIndex::new(plan);
    let mut ids = Ids::default();
    ids.theme.window = state.mode;
    state.with_env(plan, strings, router, |env| {
        let mut update = Update::new(env, &sites, &mut ids);
        let tree = Tree::create(&mut update).map_err(|e| format!("tree: {e:?}"))?;
        if state.memo.failed() {
            return Err("a mounted reader loaded a trapping derive".into());
        }
        let mut ops = std::mem::take(&mut update.ops);
        drop(update);
        views.prepare(&tree, &ids, &mut ops)?;
        let mut kernel = platform.map_or_else(exact_kernel::Kernel::with_monospace, |p| {
            exact_kernel::Kernel::new(Box::new(exact_engine_host::Measure(p)))
        });
        kernel
            .set_root_font_size(viewport.font)
            .map_err(|e| e.to_string())?;
        kernel
            .apply(0, 1, &ops)
            .map_err(|e| format!("kernel: {e:?}"))?;
        Ok((tree, kernel, ids, ops))
    })
}
