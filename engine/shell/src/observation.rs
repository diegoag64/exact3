//! Read-only executor observations; values are read from a cloned demand cache.
use crate::*;

impl Shell {
    pub(crate) fn observation_state(&self) -> State {
        self.refused_projection
            .as_deref()
            .unwrap_or(&self.state)
            .clone()
    }
    pub(crate) fn queue_basis(&self) -> exact_runner::runner::QueueBasis {
        let state = self.state.clone();
        #[cfg(test)]
        if self.seed == Some(acceptance::Seed::UnreadBasis) {
            for row in &self.plan.derives {
                let _ = self.value(&state, None, row.body, &[], &[]);
            }
        }
        exact_runner::runner::QueueBasis {
            slots: state.slots.clone(),
            derives: state.memo.root_values(self.plan.derives.len()),
            resources: state.resources.iter().map(|r| r.value.clone()).collect(),
        }
    }

    /// The complete turn checkpoint and retained publication; diagnostic records are excluded.
    pub fn checkpoint_fingerprint(&self) -> Result<Vec<u8>, String> {
        let mut bytes = format!(
            "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            self.state,
            self.tree,
            self.host,
            self.commands,
            self.work,
            self.cancelled,
            self.url,
            self.visits,
            self.queue,
            self.clock,
            self.viewport
        )
        .into_bytes();
        bytes.extend(
            format!(
                "{:?}|{:?}|{:?}",
                self.ids, self.scheduled, self.refused_projection
            )
            .bytes(),
        );
        bytes.extend(self.kernel.retained_fingerprint().bytes());
        Ok(bytes)
    }

    pub fn observed_values(&self) -> Vec<(String, String, Value)> {
        let state = self.observation_state();
        let router = self.router().ok().flatten();
        let mut out = vec![];
        for (i, row) in self.plan.slots.iter().enumerate() {
            let id = exact_plan::SlotsId(i as u32);
            if row.owner.is_none() && self.plan.locale != Some(id) && self.plan.format != Some(id) {
                out.push((
                    "slot".into(),
                    self.plan.str(row.name).into(),
                    state.slots[i].clone(),
                ));
            }
        }
        for row in self
            .plan
            .derives
            .iter()
            .filter(|r| exact_runner::runner::root_derive(r))
        {
            if let Ok(v) = self.value(&state, router.as_deref(), row.body, &[], &[]) {
                out.push(("derive".into(), self.plan.str(row.name).into(), v));
            }
        }
        for (row, r) in self.plan.resources.iter().zip(&state.resources) {
            if let Some(v) = &r.value {
                out.push((
                    "resource".into(),
                    self.plan.str(row.name).into(),
                    v.read(&self.plan),
                ));
            }
        }
        out
    }

    pub fn observed_views(&self) -> Vec<(String, Option<String>)> {
        let mut stack = self.kernel.roots();
        stack.reverse();
        let mut out = vec![];
        while let Some(id) = stack.pop() {
            let Some(n) = self.kernel.node(id) else {
                continue;
            };
            if let Some(test) = n.props.str(PropId::TestId) {
                out.push((test.into(), n.props.str(PropId::Text).map(str::to_owned)));
            }
            stack.extend(n.children().into_iter().rev());
        }
        out
    }
}
