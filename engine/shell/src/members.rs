//! Request members use the runner's canonical keyed-list evaluation.
use crate::*;
use exact_runner::held::Held;
#[derive(Clone, Debug)]
pub(crate) struct Member {
    pub family: usize,
    pub key: String,
    pub item: Value,
    pub gone: bool,
    pub row: exact_plan::ResourcesRow,
}
impl State {
    pub fn row<'a>(&'a self, plan: &'a Plan, i: usize) -> &'a exact_plan::ResourcesRow {
        self.resources[i]
            .member
            .as_ref()
            .map_or_else(|| &plan.resources[i], |m| &m.row)
    }
    pub fn retire_member(&mut self, i: usize) {
        if let Some(t) = self.resources[i].ticket.take() {
            self.issued.get_mut(&t).unwrap().1 = Verdict::Cancelled;
        }
        self.resources[i].value = None;
        self.resources[i].member.as_mut().unwrap().gone = true;
    }
}
impl Shell {
    pub(crate) fn join_members(
        &self,
        state: &mut State,
        i: usize,
        router: Option<&dyn Routing>,
    ) -> Result<(), String> {
        let elements = state
            .with_env(&self.plan, &self.strings, router, |env| {
                exact_runner::runner::resource_elements(&self.plan, &self.plan.resources[i], &env)
            })
            .map_err(|e| format!("{e:?}"))?;
        let mut order = vec![];
        for (key, item) in elements {
            let found = state.resources.iter().position(|r| {
                r.member
                    .as_ref()
                    .is_some_and(|m| m.family == i && !m.gone && m.key == key)
            });
            let m = if let Some(m) = found {
                m
            } else {
                let free = state.resources.iter().position(|r| {
                    r.member.as_ref().is_some_and(|m| m.family == i && m.gone) && r.ticket.is_none()
                });
                let mut row = self.plan.resources[i].clone();
                row.ty = self.plan.types[row.ty.0 as usize]
                    .elem
                    .ok_or("resource members need a list type")?;
                row.each = Default::default();
                let value =
                    exact_runner::runner::resource_placeholder(&self.plan, &row, &[], false)
                        .map(Held::new);
                let r = state::Resource {
                    value,
                    placeholder: true,
                    member: Some(Member {
                        family: i,
                        key,
                        item: item.clone(),
                        gone: false,
                        row,
                    }),
                    ..Default::default()
                };
                if let Some(m) = free {
                    state.resources[m] = r;
                    m
                } else {
                    state.resources.push(r);
                    state.resources.len() - 1
                }
            };
            if !order.contains(&m) {
                state.resources[m].member.as_mut().unwrap().item = item;
            }
            order.push(m);
        }
        for m in 0..state.resources.len() {
            if state.resources[m]
                .member
                .as_ref()
                .is_some_and(|m| m.family == i && !m.gone)
                && !order.contains(&m)
            {
                state.retire_member(m);
            }
        }
        let force = std::mem::take(&mut state.resources[i].force);
        for &m in &order {
            state.resources[m].force |= force;
        }
        state.resources[i].members = order;
        state
            .settling
            .as_mut()
            .unwrap()
            .resize(state.resources.len(), false);
        for &m in &state.resources[i].members {
            state.settling.as_mut().unwrap()[m] = false;
        }
        Ok(())
    }
    pub(crate) fn gather_members(&self, state: &mut State, i: usize) {
        let order = &state.resources[i].members;
        let value = Value::list(
            order
                .iter()
                .map(|&m| state.resources[m].value.as_ref().unwrap().read(&self.plan))
                .collect(),
        );
        let failed = order
            .iter()
            .find_map(|&m| state.resources[m].failed.clone());
        let r = &mut state.resources[i];
        r.value = Some(Held::new(value));
        r.failed = failed;
        r.args = Some(vec![]);
        r.placeholder = false;
    }
}
