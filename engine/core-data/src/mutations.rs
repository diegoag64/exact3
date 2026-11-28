use super::*;
use exact_plan::{MutationMode, SlotsId};
use std::collections::VecDeque;

const OUTSTANDING: usize = 64;

pub struct Send {
    pub index: usize,
    pub source: exact_plan::StrId,
    pub args: Vec<Value>,
}

/// A send waiting or starting: its fetch row, its request (none when it cannot be
/// assembled) and its number among all sends.
#[derive(Clone)]
struct Pending {
    fetch: usize,
    work: Option<HttpRequest>,
    seq: u64,
}

#[derive(Clone, Default)]
pub(crate) struct Mutation {
    active: Vec<(Capability, u64)>,
    waiting: VecDeque<Pending>,
    concluded: u64,
    failed: bool,
}

impl Mutation {
    /// A send concluded: a newer conclusion stands in parallel mode, any in the others.
    fn conclude(&mut self, parallel: bool, seq: u64, failed: bool) -> bool {
        let newest = !parallel || seq >= self.concluded;
        if newest {
            self.concluded = seq;
            self.failed = failed;
        }
        newest
    }
}

#[derive(Default)]
pub struct MutationChanges {
    rows: BTreeMap<usize, Mutation>,
    opens: Vec<(usize, Pending)>,
    opening: BTreeMap<usize, usize>,
    drops: Vec<Capability>,
    refresh_writers: BTreeMap<usize, usize>,
    sent: u64,
    pub value: Option<(SlotsId, Value)>,
    pub refresh: Vec<usize>,
}

impl MutationChanges {
    pub fn flags(&self) -> impl Iterator<Item = (usize, bool, bool)> + '_ {
        self.rows.iter().map(|(&i, row)| {
            (
                i,
                !row.active.is_empty() || !row.waiting.is_empty() || self.opening.contains_key(&i),
                row.failed,
            )
        })
    }

    /// Each unsettled send is a writer of its declared refresh targets. A
    /// failure reconciles only targets whose last writer has gone.
    fn adjust_refreshes(
        &mut self,
        data: &Data,
        plan: &Plan,
        index: usize,
        delta: isize,
        ended: Option<bool>,
    ) -> Result<(), CoreFault> {
        if delta != 0 {
            for id in plan.mutations[index].refreshes.iter() {
                let resource = plan.mutation_refreshe(id).resource.0 as usize;
                let count = self
                    .refresh_writers
                    .entry(resource)
                    .or_insert_with(|| data.refresh_count(resource));
                *count = count
                    .checked_add_signed(delta)
                    .ok_or(CoreFault::InvalidPlan)?;
                if ended.is_some_and(|landed| landed || *count == 0) {
                    self.refresh.push(resource);
                }
            }
        }
        Ok(())
    }
}

impl Data {
    fn refresh_count(&self, resource: usize) -> usize {
        #[cfg(all(test, debug_assertions))]
        self.refresh_reads.set(self.refresh_reads.get() + 1);
        self.refresh_writers[resource]
    }

    /// Removes a spent send and returns its number.
    pub(crate) fn remove_mutation(&mut self, index: usize, cap: Capability) -> u64 {
        let active = &mut self.mutations[index].active;
        let seq = active
            .iter()
            .find(|(live, _)| *live == cap)
            .map_or(0, |a| a.1);
        active.retain(|(live, _)| *live != cap);
        seq
    }

    pub fn mutations(
        &self,
        plan: &Plan,
        sends: Vec<Send>,
        landed: Option<(Capability, Option<Value>)>,
    ) -> Result<MutationChanges, CoreFault> {
        let mut result = MutationChanges {
            sent: self.sent,
            ..MutationChanges::default()
        };
        for &(target, seq) in self.pending_failures() {
            let Target::Mutation { index, .. } = target else {
                continue;
            };
            result.adjust_refreshes(self, plan, index, -1, Some(false))?;
            let mut candidate = result
                .rows
                .remove(&index)
                .unwrap_or_else(|| self.mutations[index].clone());
            candidate.conclude(
                plan.mutations[index].mode == MutationMode::Parallel,
                seq,
                true,
            );
            result.start_waiting(self, plan, index, &mut candidate)?;
            result.rows.insert(index, candidate);
        }
        if let Some((cap, value)) = landed {
            let Some(Target::Mutation { index, .. }) = self.target(cap) else {
                return Err(CoreFault::InvalidPlan);
            };
            let row = &plan.mutations[index];
            let mut candidate = result
                .rows
                .remove(&index)
                .unwrap_or_else(|| self.mutations[index].clone());
            let seq = candidate
                .active
                .iter()
                .find(|(live, _)| *live == cap)
                .map(|a| a.1)
                .ok_or(CoreFault::InvalidPlan)?;
            candidate.active.retain(|(live, _)| *live != cap);
            if candidate.conclude(row.mode == MutationMode::Parallel, seq, value.is_none()) {
                result.value = value
                    .as_ref()
                    .map(|answer| (row.slot, Value::some(answer.clone())));
            }
            result.adjust_refreshes(self, plan, index, -1, Some(value.is_some()))?;
            result.start_waiting(self, plan, index, &mut candidate)?;
            result.rows.insert(index, candidate);
        }
        for Send {
            index,
            source,
            args,
        } in sends
        {
            let row = &plan.mutations[index];
            let fetch = *self
                .fetch_by_source
                .get(&source.0)
                .ok_or(CoreFault::InvalidPlan)?;
            let link = self.fetch_link.ok_or(CoreFault::InvalidPlan)?;
            let signature = plan
                .sources
                .get(plan.fetches[fetch].source.0 as usize)
                .ok_or(CoreFault::InvalidPlan)?;
            if args.len() != signature.params.len as usize || !args.iter().all(finite) {
                return Err(CoreFault::InvalidPlan);
            }
            let work = (link.request)(plan, &plan.fetches[fetch], &args);
            let mut candidate = result
                .rows
                .remove(&index)
                .unwrap_or_else(|| self.mutations[index].clone());
            let staged = result.opening.get(&index).copied().unwrap_or(0);
            result.sent = result
                .sent
                .checked_add(1)
                .ok_or(CoreFault::ResourceExhausted)?;
            let pending = Pending {
                fetch,
                work,
                seq: result.sent,
            };
            let mut delta = 1;
            match row.mode {
                MutationMode::Queue
                    if staged > 0
                        || !candidate.active.is_empty()
                        || !candidate.waiting.is_empty() =>
                {
                    if candidate.waiting.len() >= OUTSTANDING {
                        return Err(CoreFault::BudgetExceeded);
                    }
                    candidate.waiting.push_back(pending);
                    result.adjust_refreshes(self, plan, index, delta, None)?;
                    result.rows.insert(index, candidate);
                    continue;
                }
                MutationMode::Parallel if candidate.active.len() + staged >= OUTSTANDING => {
                    return Err(CoreFault::BudgetExceeded)
                }
                MutationMode::Newest => {
                    if !candidate.active.is_empty() || staged > 0 {
                        delta -= 1;
                    }
                    result
                        .drops
                        .extend(candidate.active.drain(..).map(|(cap, _)| cap));
                }
                _ => {}
            }
            result.adjust_refreshes(self, plan, index, delta, None)?;
            result.start(self, plan, index, &mut candidate, pending)?;
            result.rows.insert(index, candidate);
        }
        Ok(result)
    }

    pub(crate) fn prepare_mutations(
        &mut self,
        plan: &Plan,
        turn: &mut Turn<'_>,
        changes: MutationChanges,
        prepared: &mut Prepared,
    ) -> Result<(), CoreFault> {
        let MutationChanges {
            mut rows,
            opens,
            drops,
            refresh_writers,
            sent: changes_sent,
            ..
        } = changes;
        let changes_sent = changes_sent.max(prepared.sent);
        self.http
            .try_reserve(prepared.changes.len() + opens.len())?;
        self.cancelled
            .try_reserve(prepared.cancelled.len() + drops.len())?;
        self.events
            .released
            .try_reserve(prepared.changes.len() + opens.len())?;
        self.events
            .cancelled
            .try_reserve(prepared.cancelled.len() + drops.len())?;
        prepared.cancelled.try_reserve(drops.len() + opens.len())?;
        prepared.sends.try_reserve(opens.len())?;
        for cap in drops {
            prepared.retire(turn, cap)?;
        }
        for (index, pending) in opens {
            let request = pending.work.ok_or(CoreFault::InvalidPlan)?;
            let row = &plan.mutations[index];
            let candidate = rows.get_mut(&index).ok_or(CoreFault::InvalidPlan)?;
            if row.mode == MutationMode::Newest {
                for (old, _) in candidate.active.drain(..) {
                    prepared.retire(turn, old)?;
                }
            }
            let capability = prepared.issue(turn)?;
            candidate.active.push((capability, pending.seq));
            let work = HttpWork {
                target: plan.str(row.name).to_owned(),
                request,
                forced: false,
            };
            let target = Target::Mutation {
                index,
                fetch: pending.fetch,
            };
            prepared
                .sends
                .push((IssuedHttp { capability, work }, target));
        }
        prepared.cancelled.sort_unstable();
        prepared.mutations = rows;
        prepared.refresh_writers = refresh_writers;
        prepared.sent = changes_sent;
        Ok(())
    }
}

impl MutationChanges {
    /// A send starts: it is released, or, when its request cannot be assembled, it is a
    /// writer that ends failed in this turn, as a failed reply would end it.
    fn start(
        &mut self,
        data: &Data,
        plan: &Plan,
        index: usize,
        candidate: &mut Mutation,
        pending: Pending,
    ) -> Result<(), CoreFault> {
        if pending.work.is_some() {
            // A send that starts clears the failure an earlier one left.
            candidate.failed = false;
            self.opens.push((index, pending));
            *self.opening.entry(index).or_default() += 1;
            return Ok(());
        }
        let parallel = plan.mutations[index].mode == MutationMode::Parallel;
        candidate.conclude(parallel, pending.seq, true);
        self.adjust_refreshes(data, plan, index, -1, Some(false))
    }

    /// A queue starts its next waiting send once nothing of its own is live.
    fn start_waiting(
        &mut self,
        data: &Data,
        plan: &Plan,
        index: usize,
        candidate: &mut Mutation,
    ) -> Result<(), CoreFault> {
        while candidate.active.is_empty() && !self.opening.contains_key(&index) {
            let Some(next) = candidate.waiting.pop_front() else {
                break;
            };
            self.start(data, plan, index, candidate, next)?;
        }
        Ok(())
    }
}

#[cfg(all(test, debug_assertions))]
mod tests;
