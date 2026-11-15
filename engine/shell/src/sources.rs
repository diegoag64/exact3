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
                self.plan.str(self.plan.resources[*r].name)
            }
            Target::Mutation(m, _, _) => self.plan.str(self.plan.mutations[*m].name),
        }
        .to_string();
        let capability = Capability(CapabilityInfo {
            ticket,
            session: self.session,
            generation: 1,
            owner: ticket,
            kind: exact_model::Kind::OneShot,
        });
        state.issued.insert(ticket, (target, Verdict::Queued));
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
                    false,
                    false,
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
        state.settling = Some(vec![false; self.plan.resources.len()]);
        while state.settling.as_ref().unwrap().iter().any(|s| !s) {
            let mut progress = false;
            for (i, row) in self.plan.resources.iter().enumerate() {
                if state.settling.as_ref().unwrap()[i] {
                    continue;
                }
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
                    .map(|a| self.value(state, router, self.plan.arg(a).expr, &[], &[]))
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
                let forced = resource.force || (!resource.gate && !row.gate.is_empty());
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
                self.plan.resources[*r].ty,
                self.plan.str(self.plan.resources[*r].source),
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
                    Ok(exact_js_value::from_json(&json, &shape).map_err(|e| e.to_string())?)
                }
                Outcome::Failed { kind, message } => Err(Failure {
                    code: FailureCode::of_kind(kind),
                    message,
                    reason: String::new(),
                }),
                _ => unreachable!(),
            }
        };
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
                for r in self.plan.mutations[*m].refreshes.iter() {
                    state.resources[self.plan.mutation_refreshe(r).resource.0 as usize].force =
                        true;
                }
            }
        }
        Ok(succeeded)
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
