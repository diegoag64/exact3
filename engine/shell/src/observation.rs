//! Read-only executor observations; values are read from a cloned demand cache.
use crate::*;

impl Shell {
    /// The complete turn checkpoint and retained publication; diagnostic records are excluded.
    pub fn checkpoint_fingerprint(&self) -> Result<Vec<u8>, String> {
        let mut bytes = format!(
            "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            self.state,
            self.tree,
            self.views,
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
        #[cfg(debug_assertions)]
        bytes.extend(format!("{:?}", self.ids).bytes());
        bytes.extend(self.kernel.export(None).map_err(|e| e.to_string())?);
        Ok(bytes)
    }

    pub fn observed_values(&self) -> Vec<(String, String, Value)> {
        let state = self.state.clone();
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
