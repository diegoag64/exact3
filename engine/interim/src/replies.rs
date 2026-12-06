//! A reply is issued when the carrier takes ownership (LLP 1172.005 E11).
use super::*;
use exact_engine_api::reply_authority::ReplyEpoch;

/// Lands an admitted reply through the runner's fulfilment, which only this entry links.
pub(super) type LandReply<S> = fn(&mut Interim<S>, Ticket, Reply, Option<Arrival>) -> Verdict;

pub(super) struct ReplyTable<S: Answering> {
    pub(super) collect: fn(&mut Interim<S>, Option<Ticket>) -> (Vec<Ticket>, Vec<Ticket>),
    pub(super) land: LandReply<S>,
    settle_aborts: Option<fn(&mut Interim<S>) -> Option<Verdict>>,
    /// The runner's fulfilment, which a lent clock installs for a wake that expires under it.
    pub(super) driver: exact_runner::runner::ReplyDriver<S>,
}

/// One reference, so an unselected entry is a null pointer: functions under an `Option` would
/// leave `None`'s later slots undefined, and the optimizer fills them with the landing.
pub(super) struct ReplyLinks<S: Answering>(&'static ReplyTable<S>);

impl<S: Answering> ReplyLinks<S> {
    pub(super) const LINKED: Self = Self(&ReplyTable {
        collect: Interim::collect_replies,
        land: Interim::land_observed_reply,
        settle_aborts: None,
        driver: Runner::reply_driver(),
    });

    pub(super) const FOR_REQUESTS: Self = if S::SETTLES_ABORTS {
        Self(&ReplyTable {
            settle_aborts: Some(Interim::land_aborts),
            ..*Self::LINKED.0
        })
    } else {
        Self::LINKED
    };
}

impl<S: Answering> std::ops::Deref for ReplyLinks<S> {
    type Target = ReplyTable<S>;

    fn deref(&self) -> &ReplyTable<S> {
        self.0
    }
}

impl<S: Answering> Copy for ReplyLinks<S> {}
impl<S: Answering> Clone for ReplyLinks<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl Capability {
    pub(super) fn info(&self) -> CapabilityInfo {
        CapabilityInfo {
            ticket: self.ticket,
            session: self.session,
            generation: self.generation,
            owner: self.owner,
            kind: exact_model::Kind::OneShot,
        }
    }
}

pub(super) struct ReplyBook<C: ClockStorage> {
    pub(super) epoch: ReplyEpoch,
    pub(super) clock: C,
    pub(super) posted_stamps: posted::QueueStamps<C::Arrival, C::Shown>,
    #[cfg(test)]
    pub(super) omit: Option<reply_authority::Comparison>,
    #[cfg(test)]
    pub(super) input_cost: std::cell::Cell<[usize; 2]>,
    #[cfg(test)]
    pub(super) read_owner_twice: bool,
    #[cfg(test)]
    pub(super) queue_seed: Option<super::input::QueueSeed>,
    #[cfg(test)]
    pub(super) queue_visits: usize,
    pub(super) last_owner: u64,
    pub(super) owners: BTreeMap<Ticket, u64>,
}

impl<C: ClockStorage> Default for ReplyBook<C> {
    fn default() -> Self {
        Self {
            epoch: Default::default(),
            clock: Default::default(),
            posted_stamps: Default::default(),
            #[cfg(test)]
            omit: None,
            #[cfg(test)]
            input_cost: Default::default(),
            #[cfg(test)]
            read_owner_twice: false,
            #[cfg(test)]
            queue_seed: None,
            #[cfg(test)]
            queue_visits: 0,
            last_owner: 0,
            owners: BTreeMap::new(),
        }
    }
}

impl<C: ClockStorage> ReplyBook<C> {
    #[inline(always)]
    pub(super) fn compares(&self, _field: reply_authority::Comparison) -> bool {
        #[cfg(test)]
        {
            let mut cost = self.input_cost.get();
            cost[0] += 1;
            self.input_cost.set(cost);
            self.omit != Some(_field)
        }
        #[cfg(not(test))]
        true
    }

    #[inline(never)]
    pub(super) fn issue(&mut self, capability: &mut Capability) {
        let ticket = capability.ticket;
        let owner = self
            .last_owner
            .checked_add(1)
            .expect("request owner space exhausted");
        let (info, stamp) = self
            .epoch
            .issue_for_owner(capability.session, ticket, owner);
        self.last_owner = owner;
        capability.generation = info.generation;
        capability.owner = info.owner;
        capability.stamp = Some(stamp);
        // The runner reserves tickets for abandoned work too.
        if info.owner != ticket {
            self.owners.insert(ticket, info.owner);
        }
    }

    pub(super) fn forget(&mut self, ticket: Ticket) {
        self.owners.remove(&ticket);
    }

    #[inline(never)]
    fn admit(
        &self,
        session: u64,
        work: &Capability,
        issued: &BTreeMap<Ticket, Verdict>,
    ) -> Verdict {
        let stamp = work
            .stamp
            .as_ref()
            .expect("take the work through the engine's carrier");
        self.epoch.admit(session, &work.info(), stamp, |ticket| {
            let status = *issued.get(&ticket)?;
            let owner = self.owners.get(&ticket).copied().unwrap_or(ticket);
            Some((owner, status))
        })
    }
}

impl<S: Answering> Interim<S> {
    fn collect_replies(&mut self, delivered: Option<Ticket>) -> (Vec<Ticket>, Vec<Ticket>) {
        #[cfg(test)]
        {
            self.at.request_collections += 1;
        }
        if S::CALLS {
            if let (Some(ticket), Some(runner)) = (delivered, self.runner.as_mut()) {
                if self.at.issued.get(&ticket) == Some(&Verdict::Consumed) {
                    Self::retire_ticket(
                        &mut self.at,
                        &mut self.replies,
                        runner,
                        ticket,
                        Verdict::Consumed,
                    );
                }
            }
        }
        self.retain_routes();
        let at = &mut self.at;
        let (mut released, mut cancelled) = (Vec::new(), Vec::new());
        if let Some(runner) = &mut self.runner {
            for out in runner.take_requests() {
                let ticket = out.ticket;
                let mut capability = Capability {
                    ticket,
                    session: self.scene.session(),
                    generation: 1,
                    owner: 0,
                    stamp: None,
                };
                at.issued.insert(ticket, Verdict::Queued);
                released.push(ticket);
                if S::CALLS {
                    self.replies
                        .get_or_insert_with(Default::default)
                        .issue(&mut capability);
                }
                if record::call_issued!(self, runner, out, capability, S) {
                    continue;
                }
                at.work.push(Work {
                    capability,
                    target: out.target,
                    method: out.request.method,
                    url: out.request.url,
                    headers: out.request.headers,
                    body: out.request.body,
                    forced: out.forced,
                });
            }
            for (ticket, status) in &mut at.issued {
                #[cfg(test)]
                {
                    at.reply_cost[0] += 1;
                }
                if Self::ticket_cancelled(runner, *ticket, *status) {
                    *status = Verdict::Cancelled;
                    cancelled.push(*ticket);
                }
            }
        }
        Self::keep_cancelled(
            at,
            &mut self.replies,
            self.runner.as_mut(),
            record::settled!(self, cancelled),
        );
        (released, cancelled)
    }

    #[inline(never)]
    pub(super) fn released_work(&mut self) -> Vec<Work<Capability>> {
        if self.reply_links.is_none() {
            return Vec::new();
        }
        let mut work = std::mem::take(&mut self.at.work);
        if !S::CALLS && !work.is_empty() {
            let replies = self.replies.get_or_insert_with(Default::default);
            for item in &mut work {
                replies.issue(&mut item.capability);
            }
        }
        work
    }

    /// A session records the reply at admission, before the runner takes ownership.
    /// The error branch has no turn to replay.
    pub fn deliver_recorded(
        &mut self,
        capability: &Capability,
        reply: Reply,
        admitted: impl FnOnce(&Reply),
    ) -> Result<Verdict, Verdict> {
        self.deliver_with_observation(capability, reply, None, admitted)
    }

    /// Replay a recorded reply with the live observation captured for that turn.
    #[doc(hidden)]
    pub fn replay_delivery(
        &mut self,
        capability: &Capability,
        reply: Reply,
        arrival: Option<Arrival>,
    ) -> Verdict {
        if arrival.is_some_and(|arrival| {
            !S::Clock::SELECTED
                || arrival.ms() > exact_runner::MAX_CLOCK_MS
                || arrival
                    .observed_ms()
                    .is_some_and(|at| at > exact_runner::MAX_CLOCK_MS)
        }) {
            return Verdict::AppRefused;
        }
        self.deliver_with_observation(capability, reply, arrival, |_| {})
            .unwrap_or_else(|verdict| self.record_delivery(capability.ticket, verdict, None))
    }

    fn deliver_with_observation(
        &mut self,
        capability: &Capability,
        reply: Reply,
        recorded: Option<Arrival>,
        admitted: impl FnOnce(&Reply),
    ) -> Result<Verdict, Verdict> {
        // Without the reply entry no ticket was issued: the reply is refused as unknown.
        let Some(links) = self.reply_links else {
            return Err(self.unknown_reply(capability));
        };
        self.admit_reply(capability)?;
        admitted(&reply);
        Ok((links.land)(self, capability.ticket, reply, recorded))
    }

    /// Whether a reply under `capability` would be admitted, checked as a delivery checks it,
    /// for an engine that must settle nothing before a refused reply.
    #[doc(hidden)]
    pub fn admits_reply(&self, capability: &Capability) -> Result<(), Verdict> {
        match self.reply_links {
            Some(_) => self.admit_reply(capability),
            None => Err(self.unknown_reply(capability)),
        }
    }

    fn unknown_reply(&self, capability: &Capability) -> Verdict {
        let session = self.scene.session();
        if capability.session != session {
            return Verdict::WrongSession;
        }
        if S::Clock::SELECTED || S::CAPTURES_SHOWN {
            if let Some(book) = self.replies.as_deref() {
                let stamp = capability
                    .stamp
                    .as_ref()
                    .expect("take the work through the engine's carrier");
                return book
                    .epoch
                    .admit(session, &capability.info(), stamp, |_| None);
            }
        }
        Verdict::StaleGeneration
    }

    fn admit_reply(&self, capability: &Capability) -> Result<(), Verdict> {
        let verdict = match self.replies.as_deref() {
            Some(book) => book.admit(self.scene.session(), capability, &self.at.issued),
            None => self.unknown_reply(capability),
        };
        match verdict {
            Verdict::Queued => Ok(()),
            Verdict::UnknownCapability => Err(self.past_ticket(capability.ticket)),
            verdict => Err(verdict),
        }
    }

    fn land_observed_reply(
        &mut self,
        ticket: Ticket,
        reply: Reply,
        recorded: Option<Arrival>,
    ) -> Verdict {
        if S::Clock::SELECTED {
            self.with_input_observation(recorded, |me| me.land_reply(ticket, reply))
        } else {
            self.land_reply(ticket, reply)
        }
    }

    #[inline(never)]
    fn land_reply(&mut self, ticket: Ticket, reply: Reply) -> Verdict {
        self.land_outcome(ticket, false, |source, plan| {
            source.land(plan, ticket, reply)
        })
    }

    /// Settle aborted requests through the selected requests entry.
    #[doc(hidden)]
    pub fn selected_aborts(&mut self) -> Option<Verdict> {
        (self.reply_links?.settle_aborts?)(self)
    }

    fn land_aborts(&mut self) -> Option<Verdict> {
        self.runner.as_mut()?.collect_aborts();
        let mut settled = None;
        while let Some((ticket, outcome)) = self.runner.as_mut().unwrap().take_aborted_answer() {
            let verdict = self.land_outcome(ticket, true, |_, _| Ok(outcome));
            if settled.is_none() || settled == Some(Verdict::Accepted) {
                settled = Some(verdict);
            }
        }
        let mut aborted = self.runner.as_mut().unwrap().take_explicit_aborts();
        if !aborted.is_empty() {
            aborted.sort_unstable();
            self.at
                .work
                .retain(|work| aborted.binary_search(&work.capability.ticket).is_err());
        }
        settled
    }

    fn land_outcome(
        &mut self,
        ticket: Ticket,
        internal_abort: bool,
        resolve: impl FnOnce(&mut S, &Plan) -> Result<Outcome, String>,
    ) -> Verdict {
        self.turn_with_resource(Cause::Deliver(ticket), |me| {
            let runner = me.runner.as_mut().expect("issued work has a runner");
            // While a refused projection is owed, what a reply can change of its inputs: the
            // target's retained answer and the store, beside the statuses it read.
            let before = S::reply_status(runner).map(|_| {
                let target = runner.reply_target(ticket);
                let value = target.map(|target| (target, runner.reply_value(target).cloned()));
                (value, runner.reply_store_revision())
            });
            let (outcome, invalid) = match resolve(runner.data(), &me.plan) {
                Ok(outcome) => (outcome, None),
                Err(why) => {
                    // Spent, as a refused commit's completion is (LLP 1172.005 E12): the target
                    // fails with the cause and keeps its last value.
                    let failed = Outcome::Failed {
                        kind: RunnerFailure::Unsupported,
                        message: why.clone(),
                    };
                    (failed, Some(why))
                }
            };
            // Work collection retires an aborted ticket as cancelled once it no longer holds.
            if !internal_abort
                && !matches!(
                    outcome,
                    Outcome::Failed {
                        kind: RunnerFailure::Aborted,
                        ..
                    }
                )
            {
                *me.at.issued.get_mut(&ticket).unwrap() = Verdict::Consumed;
            }
            let mut refusal = None;
            let fulfilled = runner.fulfill_reporting_refusal(ticket, outcome, &mut refusal);
            // A refused reply can still settle its target's statuses through the rollback.
            let attempted = fulfilled.as_ref().map_or(true, Option::is_some) || refusal.is_some();
            let (landed, error, settled) = match fulfilled {
                Ok(landed) => (
                    landed.is_some(),
                    runner.land_then_for_reply().error,
                    refusal.is_some(),
                ),
                Err(error) => (false, Some(error), false),
            };
            let changed = attempted
                && before.is_some_and(|(value, store)| {
                    S::reply_status_changed(runner)
                        || runner.reply_store_revision() != store
                        || value.is_some_and(|(target, value)| {
                            !exact_runner::compare::equivalent_opt(
                                &value,
                                &runner.reply_value(target).cloned(),
                            )
                        })
                });
            if let Some(why) = invalid {
                me.at.refusal = Some(why);
                me.retire_after_commit(landed || settled);
                return (Verdict::ReplyRefused, changed);
            }
            let verdict = match (refusal.or(error), landed) {
                (Some(e), _) => {
                    me.at.refusal = Some(format!("{e:?}"));
                    // The failure settlement committed, so an arm from before it is stale.
                    me.retire_after_commit(settled);
                    Verdict::CommitRefused
                }
                (None, false) => Verdict::Cancelled,
                (None, true) => Verdict::Accepted,
            };
            (verdict, changed)
        })
    }
}
