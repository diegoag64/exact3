use crate::*;
use exact_js_value::Shape;
use exact_runner::{
    failure::{Failure, FailureCode},
    held::Held,
    runner::decode_source_reply,
    Outcome, Response, RunnerError,
};

impl Shell {
    pub(crate) fn request(
        &self,
        state: &mut State,
        target: Target,
        source: &str,
        args: &[Value],
        forced: bool,
    ) -> Result<(), String> {
        exact_runner::runner::check_arguments(source, args).map_err(|e| format!("{e:?}"))?;
        #[allow(unused_mut)]
        let mut request = if self.plan.fetch_named(source).is_some() {
            exact_runner::runner::declared_request(&self.plan, source, args, |_| None)
                .map_err(|e| format!("{e:?}"))?
        } else {
            (self.sources)(source, args)?
        };
        #[cfg(test)]
        if self.seed == Some(acceptance::Seed::RequestUrl) {
            request.url.push_str("/wrong");
        }
        let ticket = state.next_ticket;
        state.next_ticket = ticket.checked_add(1).ok_or("ticket space exhausted")?;
        let name = match &target {
            Target::Resource(r) => {
                state.resources[*r].ticket = Some(ticket);
                self.plan.str(state.row(&self.plan, *r).name)
            }
            Target::Mutation(m, _, _) => self.plan.str(self.plan.mutations[*m].name),
        }
        .to_string();
        // The candidate's ticket allocator advances only when its turn is accepted.
        let (info, stamp) = state
            .reply_epoch
            .issue_for_owner(self.session, ticket, ticket);
        state.issued.insert(ticket, (target, Verdict::Queued));
        let capability = Capability(info, stamp);
        state.staged.push(Work {
            capability,
            target: name,
            method: request.method,
            url: request.url,
            headers: request.headers,
            body: request.body,
            forced,
        });
        Ok(())
    }
    pub(crate) fn forget_mutation(state: &mut State, m: usize) {
        for (target, verdict) in state.issued.values_mut() {
            if matches!(target, Target::Mutation(old, _, _) if *old == m)
                && *verdict == Verdict::Queued
            {
                *verdict = Verdict::Cancelled;
            }
        }
        state.refresh_writes[m] = 0;
        state.pending_mutations[m] = false;
        state.failed_mutations[m] = None;
    }
    pub(crate) fn stage_send(
        &self,
        state: &mut State,
        m: usize,
        source: &str,
        args: &[Value],
    ) -> Result<(), String> {
        let cancel = exact_runner::runner::newest_wins(self.plan.mutations[m].mode);
        #[cfg(test)]
        let cancel = cancel && self.seed != Some(acceptance::Seed::Superseded);
        if cancel {
            Self::forget_mutation(state, m);
        }
        if self.plan.mutations[m].refreshes.len != 0 {
            state.refresh_writes[m] += 1;
        }
        #[cfg(test)]
        let queue = self.seed != Some(acceptance::Seed::Queue);
        #[cfg(not(test))]
        let queue = true;
        if queue
            && self.plan.mutations[m].mode == exact_plan::MutationMode::Queue
            && !exact_runner::runner::queue_asks_now(
                exact_runner::runner::mutation_idle(
                    state.in_flight(m) > 0,
                    state.armed.contains_key(&m),
                    state.next_due[m].is_finite(),
                    state.stalled.contains_key(&m),
                ),
                !state.waiting[m].is_empty(),
            )
        {
            if state.waiting[m].len() >= exact_runner::runner::QUEUE_BOUND {
                return Err("the mutation queue is full; wait for a reply".into());
            }
            state.waiting[m].push_back((source.into(), args.to_vec()));
            state.pending_mutations[m] = true;
            return Ok(());
        }
        if self.plan.mutations[m].mode == exact_plan::MutationMode::Parallel {
            exact_runner::runner::check_parallel_bound(
                self.plan.str(self.plan.mutations[m].name),
                state.in_flight(m),
                0,
            )
            .map_err(|e| format!("{e:?}; wait for a reply"))?;
        }
        state.pending_mutations[m] = true;
        state.failed_mutations[m] = None;
        self.request(
            state,
            Target::Mutation(m, source.into(), state.next_ticket),
            source,
            args,
            false,
        )
    }
    pub(crate) fn settle(
        &self,
        state: &mut State,
        router: Option<&dyn Routing>,
    ) -> Result<(), String> {
        #[cfg(test)]
        {
            state.expose_unsettled = self.seed == Some(acceptance::Seed::GateOrder);
        }
        state.settling = Some(vec![false; state.resources.len()]);
        let mut joined = std::collections::BTreeSet::new();
        while state.settling.as_ref().unwrap().iter().any(|s| !s) {
            let mut progress = false;
            for i in 0..state.resources.len() {
                let row = state.row(&self.plan, i).clone();
                if state.settling.as_ref().unwrap()[i] {
                    continue;
                }
                if row.each.len != 0 {
                    if !joined.contains(&i) {
                        match self.join_members(state, i, router) {
                            Ok(()) => {
                                joined.insert(i);
                                progress = true;
                            }
                            Err(e) if e.contains("Pending ") => continue,
                            Err(e) => return Err(e),
                        }
                    } else if state.resources[i]
                        .members
                        .iter()
                        .all(|&m| state.settling.as_ref().unwrap()[m])
                    {
                        self.gather_members(state, i);
                        state.settling.as_mut().unwrap()[i] = true;
                        progress = true;
                    }
                    continue;
                }
                if let Some(member) = &state.resources[i].member {
                    let order = joined
                        .contains(&member.family)
                        .then(|| state.resources[member.family].members.as_slice());
                    #[cfg(test)]
                    if self.seed == Some(acceptance::Seed::MemberEarly)
                        && self.plan.slots.iter().enumerate().any(|(i, s)| {
                            self.plan.str(s.name) == "divisor"
                                && state.slots[i] == Value::Number(0.)
                        })
                    {
                        state.settling.as_mut().unwrap()[i] = true;
                        progress = true;
                        continue;
                    }
                    match exact_runner::runner::listed_member(member.gone, order, i) {
                        None => continue,
                        Some(false) => {
                            state.settling.as_mut().unwrap()[i] = true;
                            progress = true;
                            continue;
                        }
                        Some(true) => {}
                    }
                }
                let params = state.resources[i]
                    .member
                    .as_ref()
                    .map(|m| vec![m.item.clone()])
                    .unwrap_or_default();
                let gate = match row
                    .gate
                    .iter()
                    .next()
                    .map(|a| self.value(state, router, self.plan.arg(a).expr, &[], &[]))
                    .transpose()
                {
                    Ok(v) => v.is_none_or(|v| v == Value::Bool(true)),
                    Err(e) if e.starts_with("Pending ") => continue,
                    Err(e) => return Err(e),
                };
                if !gate {
                    if let Some(t) = state.resources[i].ticket.take() {
                        state.issued.get_mut(&t).unwrap().1 = Verdict::Cancelled;
                    }
                    state.resources[i].slept = true;
                    state.resources[i].gate = false;
                    #[cfg(test)]
                    let clear = self.seed != Some(acceptance::Seed::CloseFailure);
                    #[cfg(not(test))]
                    let clear = true;
                    if clear {
                        exact_runner::runner::clear_closed_failure(&mut state.resources[i].failed);
                    }
                    state.settling.as_mut().unwrap()[i] = true;
                    progress = true;
                    continue;
                }
                let args = match row
                    .args
                    .iter()
                    .map(|a| self.value(state, router, self.plan.arg(a).expr, &[], &params))
                    .collect::<Result<Vec<_>, _>>()
                {
                    Ok(args) => args,
                    Err(e) if e.starts_with("Pending ") => continue,
                    Err(e) => return Err(e),
                };
                let resource = &state.resources[i];
                let changed = resource
                    .args
                    .as_ref()
                    .is_none_or(|old| !exact_runner::runner::same_resource_arguments(old, &args));
                // A wake is a gate that was read closed and now opens. A gate first read
                // open has slept through nothing, and its request is not forced.
                let forced = resource.force || (resource.slept && !resource.gate);
                if changed || forced {
                    if let Some(t) = state.resources[i].ticket.take() {
                        state.issued.get_mut(&t).unwrap().1 = Verdict::Cancelled;
                    }
                    state.resources[i].gate = true;
                    state.resources[i].args = Some(args.clone());
                    state.resources[i].failed = None;
                    state.resources[i].force = false;
                    #[cfg(test)]
                    if self.seed == Some(acceptance::Seed::Revisit)
                        && state.resources[i].seen.contains(&args)
                    {
                        state.settling.as_mut().unwrap()[i] = true;
                        progress = true;
                        continue;
                    }
                    let source = self.plan.str(row.source);
                    self.request(state, Target::Resource(i), source, &args, forced)?;
                }
                state.settling.as_mut().unwrap()[i] = true;
                progress = true;
            }
            if !progress {
                return Err("resource dependencies do not settle; repair the cycle".into());
            }
        }
        state.settling = None;
        Ok(())
    }
    pub(crate) fn answer(
        &self,
        state: &mut State,
        target: &Target,
        reply: Reply,
    ) -> Result<bool, String> {
        let (ty, source) = match target {
            Target::Resource(r) => (
                state.row(&self.plan, *r).ty,
                self.plan.str(state.row(&self.plan, *r).source),
            ),
            Target::Mutation(m, source, _) => (self.plan.mutations[*m].ty, source.as_str()),
        };
        #[cfg(test)]
        let reply = acceptance::door::seed_reply(self.seed, reply);
        let outcome = match reply {
            Reply::Response {
                status,
                headers,
                body,
            } => Outcome::Response(Response {
                status,
                headers,
                body,
            }),
            Reply::Failed { kind, message } => Outcome::Failed {
                kind: match kind {
                    exact_engine_api::FailureKind::Network => exact_runner::FailureKind::Network,
                    exact_engine_api::FailureKind::Timeout => exact_runner::FailureKind::Timeout,
                    exact_engine_api::FailureKind::Refused => exact_runner::FailureKind::Refused,
                    _ => exact_runner::FailureKind::Aborted,
                },
                message,
            },
            Reply::Called(_) => {
                return Err("the shell issues no app calls: answer HTTP work".into())
            }
            Reply::Durable(_) => {
                return Err("the shell issues no durable work: answer HTTP work".into())
            }
            #[cfg(exact_canvas_draw)]
            Reply::Drawn(_) => {
                return Err("the shell issues no canvas draws: answer HTTP work".into())
            }
        };
        let result = if self.plan.fetch_named(source).is_some() {
            decode_source_reply(&self.plan, ty, source, outcome).map_err(|error| {
                Failure::of(&RunnerError::Data {
                    resource: source.into(),
                    error,
                })
            })
        } else {
            match outcome {
                Outcome::Response(response) => {
                    let shape = Shape::from_plan(&self.plan, ty)?;
                    let json = serde_json::from_slice(&response.body).map_err(|e| e.to_string())?;
                    let value =
                        exact_js_value::from_json(&json, &shape).map_err(|e| e.to_string())?;
                    if self.plan.list_maxima.is_empty() || value.conforms(&self.plan, ty) {
                        Ok(value)
                    } else {
                        Err(Failure {
                            code: FailureCode::Shape,
                            message: format!(
                                "`{source}`: {}",
                                exact_runner::conformance_mismatch(&self.plan, &value, ty)
                            ),
                            reason: String::new(),
                        })
                    }
                }
                Outcome::Failed { kind, message } => Err(Failure {
                    code: FailureCode::of_kind(kind),
                    message,
                    reason: String::new(),
                }),
                _ => unreachable!(),
            }
        };
        self.settle_target(state, target, result)
    }
    /// What a reply or a spent completion does to its target: a resource takes
    /// the value, or keeps its value marked failed; a mutation concludes.
    pub(crate) fn settle_target(
        &self,
        state: &mut State,
        target: &Target,
        result: Result<Value, Failure>,
    ) -> Result<bool, String> {
        let succeeded = result.is_ok();
        match target {
            Target::Resource(i) => {
                let r = &mut state.resources[*i];
                r.ticket = None;
                match result {
                    Ok(v) => {
                        let args = r.args.clone().ok_or("the resource has no arguments")?;
                        #[cfg(test)]
                        {
                            r.seen.push(args.clone());
                        }
                        r.answered_args = Some(args.clone());
                        r.placeholder = false;
                        r.slept = false;
                        r.value = Some(Held::new(v));
                    }
                    Err(f) => r.failed = Some(f),
                }
            }
            Target::Mutation(m, _, number) => {
                state.pending_mutations[*m] =
                    !state.waiting[*m].is_empty() || state.in_flight(*m) > 0;
                #[cfg(test)]
                if self.seed == Some(acceptance::Seed::ParallelPending) {
                    state.pending_mutations[*m] = false;
                }
                #[cfg(test)]
                if self.seed == Some(acceptance::Seed::ParallelOlder) {
                    state.concluded[*m] = 0;
                }
                if self.plan.mutations[*m].mode != exact_plan::MutationMode::Parallel
                    || exact_runner::runner::conclude_number(&mut state.concluded[*m], *number)
                {
                    state.failed_mutations[*m] = None;
                    match result {
                        Ok(v) => {
                            state.slots[self.plan.mutations[*m].slot.0 as usize] = Value::some(v)
                        }
                        Err(f) => state.failed_mutations[*m] = Some(f),
                    }
                }
                self.end_refresh_write(state, *m, succeeded);
            }
        }
        Ok(succeeded)
    }
    pub(crate) fn end_refresh_write(&self, state: &mut State, m: usize, landed: bool) -> bool {
        if state.refresh_writes[m] == 0 {
            return false;
        }
        state.refresh_writes[m] -= 1;
        for r in self.plan.mutations[m].refreshes.iter() {
            let r = self.plan.mutation_refreshe(r).resource.0 as usize;
            #[cfg(test)]
            let landed = landed || self.seed == Some(acceptance::Seed::RefreshEarly);
            if landed
                || !exact_runner::runner::refresh_blocked(
                    &self.plan,
                    r,
                    state
                        .refresh_writes
                        .iter()
                        .enumerate()
                        .filter(|(_, n)| **n > 0)
                        .map(|(m, _)| m),
                )
            {
                state.resources[r].force = true;
            }
        }
        true
    }
    pub(crate) fn release(
        &mut self,
        state: &State,
        released: &mut Vec<Ticket>,
        cancelled: &mut Vec<Ticket>,
    ) {
        for (ticket, (_, status)) in &state.issued {
            let previous = self.state.issued.get(ticket).map(|(_, v)| *v);
            if *status == Verdict::Cancelled && previous == Some(Verdict::Queued) {
                cancelled.push(*ticket);
            }
        }
        let mut staged: Vec<_> = state.staged.iter().collect();
        staged.sort_by_key(|w| match state.issued[&w.capability.0.ticket].0 {
            Target::Resource(i) => (0, i as u64),
            _ => (1, w.capability.0.ticket),
        });
        for work in staged
            .into_iter()
            .filter(|w| state.issued[&w.capability.0.ticket].1 == Verdict::Queued)
        {
            released.push(work.capability.0.ticket);
            self.work.push(work.clone());
        }
        self.cancelled.extend(cancelled.iter());
    }
}
