use crate::runtime::{Carrier, Prepared};
use crate::subject::{Delivery, Subject};
use exact_model::fixtures::Fixture;
use exact_model::*;
use exact_runner::Runner;
use std::collections::{BTreeMap, VecDeque};

/// The reference model is a carrier ledger and proposal witness only.
/// Runner observations and transport release counts are checked independently.
pub struct RunnerSubject<S: Subject = Runner<Carrier>> {
    prepared: Prepared,
    ledger: Model<Fixture>,
    runner: Option<S>,
    bindings: BTreeMap<Ticket, (u64, RawWork)>,
    session: u64,
    bind_request: fn(&S, u64) -> RawWork,
    waiting: VecDeque<RawWork>,
    pub(crate) actual_releases: Vec<crate::differential::RequestDescription>,
    trace: Vec<Record>,
    observation: Observation,
    stored: Vec<(String, Vec<u8>)>,
    history: Vec<Command>,
    mismatches: Vec<String>,
    mounted_owner: Option<OwnerId>,
    timer_seen: Option<(u64, u64)>,
}

#[derive(Clone)]
pub enum RawWork {
    Request(u64),
    Subscription {
        ticket: u64,
        deliver: std::rc::Rc<crate::runtime::StreamDelivery>,
    },
    Timer {
        due: f64,
        serial: u64,
    },
    Scoped {
        work: Box<RawWork>,
        scope: exact_runner::runner::CompletionScope,
    },
}

impl RawWork {
    pub(crate) fn raw(&self) -> &Self {
        match self {
            Self::Scoped { work, .. } => work,
            work => work,
        }
    }

    pub(crate) fn held<S: Subject>(&self, runner: &S) -> bool {
        match self.raw() {
            Self::Request(ticket) | Self::Subscription { ticket, .. } => runner.holds(*ticket),
            Self::Timer { due, serial } => runner.timer() == Some((*due, *serial)),
            Self::Scoped { .. } => unreachable!("one scope per binding"),
        }
    }
}

fn descends_from(observation: &Observation, mut owner: OwnerId, ancestor: OwnerId) -> bool {
    loop {
        if owner == ancestor {
            return true;
        }
        match observation
            .owners
            .iter()
            .find(|row| row.id == owner)
            .and_then(|row| row.parent)
        {
            Some(parent) => owner = parent,
            None => return false,
        }
    }
}

fn owner_refusal(observation: &Observation, mut owner: OwnerId) -> Option<Verdict> {
    loop {
        let Some(row) = observation.owners.iter().find(|row| row.id == owner) else {
            return Some(Verdict::OwnerGone);
        };
        match row.life {
            Life::Retired => return Some(Verdict::OwnerGone),
            Life::Inactive => return Some(Verdict::OwnerInactive),
            Life::HiddenPaused => return Some(Verdict::OwnerPaused),
            Life::Active | Life::HiddenKept => {}
        }
        owner = row.parent?;
    }
}

fn delivery_verdict(
    delivery: Delivery,
    before: &Observation,
    ticket: Ticket,
    same_session: bool,
) -> Verdict {
    match delivery {
        Delivery::Duplicate | Delivery::Gap | Delivery::Settling => Verdict::OutOfOrder,
        Delivery::StaleConstruction if same_session => Verdict::StaleGeneration,
        Delivery::StaleConstruction => Verdict::WrongSession,
        Delivery::Ended | Delivery::Reported(Verdict::Consumed) => {
            let Some(view) = before
                .capabilities
                .iter()
                .find(|view| view.work.identity.ticket == ticket)
            else {
                return Verdict::UnknownCapability;
            };
            let identity = &view.work.identity;
            if identity.session != before.session {
                return Verdict::WrongSession;
            }
            let terminal = if delivery == Delivery::Ended {
                Verdict::Cancelled
            } else {
                Verdict::Consumed
            };
            owner_refusal(before, identity.owner).unwrap_or(terminal)
        }
        Delivery::Reported(verdict) => verdict,
    }
}

impl Prepared {
    pub fn subject(&self, mode: PressMode) -> RunnerSubject {
        match self.app {
            Fixture::Subscription => {
                self.subject_with_binding(mode, |runner: &Runner<Carrier>, ticket| {
                    match runner.bind_subscription(ticket) {
                        Some(deliver) => RawWork::Subscription {
                            ticket,
                            deliver: std::rc::Rc::new(deliver),
                        },
                        None => RawWork::Request(ticket),
                    }
                })
            }
            _ => self.subject_with(mode),
        }
    }

    pub fn subject_with<S: Subject>(&self, mode: PressMode) -> RunnerSubject<S> {
        self.subject_with_binding(mode, |_, ticket| RawWork::Request(ticket))
    }

    fn subject_with_binding<S: Subject>(
        &self,
        mode: PressMode,
        bind_request: fn(&S, u64) -> RawWork,
    ) -> RunnerSubject<S> {
        let ledger = Model::new(self.app, 100, mode);
        let observation = ledger.observe();
        RunnerSubject {
            prepared: self.clone(),
            ledger,
            runner: Some(S::boot(self, vec![])),
            bindings: BTreeMap::new(),
            session: 0,
            bind_request,
            waiting: VecDeque::new(),
            actual_releases: vec![],
            trace: vec![],
            observation,
            stored: vec![],
            history: vec![],
            mismatches: vec![],
            mounted_owner: None,
            timer_seen: None,
        }
    }
}

impl<S: Subject> RunnerSubject<S> {
    /// Release mismatches are evidence, never silently replaced with witness work.
    pub(crate) fn take_cancelled(&mut self) -> Vec<u64> {
        self.runner
            .as_mut()
            .map_or_else(Vec::new, |r| r.take_cancelled())
    }
    pub fn actual_subject(&self) -> Option<&S> {
        self.runner.as_ref()
    }

    pub fn mismatches(&self) -> &[String] {
        &self.mismatches
    }

    pub fn can_step(&self, command: &Command) -> Result<(), crate::CannotTake> {
        if let Some(r) = &self.runner {
            r.can_step(command).map_err(|lacks| crate::CannotTake {
                transition: command.to_text(),
                lacks,
            })?;
        }
        self.check_actions(command)?;
        let lacks = match command {
            Command::Suspend | Command::Resume => {
                Some("the runner has no session-suspension input")
            }
            Command::Life {
                life: Life::HiddenPaused,
                ..
            } => Some("the runner has no owner-pause input"),
            Command::Reload
                if self.prepared.app == Fixture::Timer
                    && self.runner.as_ref().is_some_and(|r| r.timer().is_some()) =>
            {
                Some(
                    "boot re-arms the root task from carried state; no UI-generation timer cancellation input exists",
                )
            }
            Command::Reload
                if matches!(
                    self.prepared.app,
                    Fixture::Durable | Fixture::Unrecoverable | Fixture::DurableOrdered
                ) && self
                    .observation
                    .requests
                    .iter()
                    .any(|r| r.outcome == exact_model::Outcome::Pending) =>
            {
                Some(
                    "the runner has no durable-operation class to preserve an in-flight operation across reload",
                )
            }
            Command::Call {
                call: Call::Sync(SyncCall::Press),
                ..
            } => Some("the shared press-equivalence probe requires an unavailable resume input"),
            Command::RestoreFrom(_) => {
                Some("the runner cannot import a durable-operation checkpoint")
            }
            Command::Retire(owner)
            | Command::Life {
                owner,
                life: Life::Inactive | Life::Retired,
            } if !matches!(
                self.prepared.app,
                Fixture::Counter | Fixture::Timer | Fixture::Subscription
            ) && self
                .mounted_owner
                .is_some_and(|sender| descends_from(&self.observation, sender, *owner)) =>
            {
                Some(
                    "Contract work belongs to the mounted root; child unmount cannot retire its request",
                )
            }
            Command::Call {
                owner, action: 0, ..
            } if self.mounted_owner.is_some_and(|sender| sender != *owner)
                && owner_refusal(&self.observation, *owner).is_none() =>
            {
                Some("the fixture has one mounted sender bound to its requesting owner")
            }
            _ => None,
        };
        match lacks {
            Some(lacks) => Err(crate::CannotTake {
                transition: command.to_text(),
                lacks: lacks.into(),
            }),
            None => Ok(()),
        }
    }

    // Admission previews the witness only. No runner, transport or ledger input
    // occurs until the entire synchronous wait and final action can be driven.
    fn check_actions(&self, command: &Command) -> Result<(), crate::CannotTake> {
        if !matches!(
            command,
            Command::Drain
                | Command::Call {
                    call: Call::Sync(_),
                    ..
                }
        ) {
            return Ok(());
        }
        let Some(runner) = self.runner.as_ref() else {
            return Ok(());
        };
        let mut occupied: std::collections::BTreeSet<_> = if self.prepared.app == Fixture::Timer {
            runner
                .timer()
                .map(|(due, _)| due)
                .map(|_| "timer".to_owned())
                .into_iter()
                .collect()
        } else {
            runner.pending().into_iter().map(|(name, _)| name).collect()
        };
        let mut preview = self.ledger.clone();
        let response = preview.step(command.clone());
        let actions = response
            .waited
            .iter()
            .enumerate()
            .map(|(index, waited)| (self.observation.queued[index].1, waited.verdict))
            .chain(std::iter::once((
                match command {
                    Command::Drain => self.observation.queued.first().map_or(2, |(_, a)| *a),
                    Command::Call { action, .. } => *action,
                    _ => unreachable!(),
                },
                response.verdict,
            )));
        for (action, verdict) in actions {
            if self.prepared.app == Fixture::Counter || action > 1 || verdict != Verdict::Accepted {
                continue;
            }
            let slots: &[&str] = match (self.prepared.app, action) {
                (Fixture::Timer, _) => &["timer"],
                (Fixture::Overlap, 0) => &["primary", "secondary"],
                (Fixture::RetiredReply, 0) if occupied.contains("primary") => &["again"],
                (Fixture::MutationRefetch, 1) if occupied.contains("secondary") => &["again"],
                (_, 0) => &["primary"],
                _ => &["secondary"],
            };
            for slot in slots {
                if !occupied.insert((*slot).into()) {
                    return Err(crate::CannotTake {
                        transition: command.to_text(),
                        lacks: "the native task or mutation supersedes its pending instance; the fixture asks for independent work".into(),
                    });
                }
            }
        }
        Ok(())
    }

    fn replaced(&mut self) {
        if self.prepared.host == crate::HostPolicy::Discard {
            self.bindings.clear();
        }
        self.waiting.clear();
        self.timer_seen = None;
    }

    fn settle_action(&mut self, action: u16, refuse: bool) -> bool {
        self.runner
            .as_mut()
            .expect("a live session has a subject")
            .action(action, refuse)
    }

    fn releases(&mut self, response: &mut Response, before: &Observation) {
        let Some(r) = self.runner.as_mut() else {
            return;
        };
        let requests = r.take_requests();
        self.actual_releases
            .extend(requests.iter().map(|(_, d)| d.clone()));
        self.waiting.extend(
            requests
                .into_iter()
                .map(|(ticket, _)| r.bind_work((self.bind_request)(r, ticket))),
        );
        if self.prepared.app == Fixture::Timer {
            let timer = r.timer();
            let identity = timer.map(|(due, serial)| (due.to_bits(), serial));
            if identity != self.timer_seen
                && let Some((due, serial)) = timer
            {
                self.waiting
                    .push_back(r.bind_work(RawWork::Timer { due, serial }));
            }
            self.timer_seen = identity;
        }
        let expected: Vec<_> = response
            .observation
            .outbox
            .iter()
            .skip(before.outbox.len())
            .cloned()
            .collect();
        let mut missing = vec![];
        for work in &expected {
            if let Some(raw) = self.waiting.pop_front() {
                self.bindings
                    .insert(work.identity.ticket, (self.session, raw));
            } else {
                missing.push(work.identity.ticket);
            }
        }
        if !missing.is_empty() {
            self.mismatches.push(format!(
                "Input {}: runner has no work for tickets {:?}.",
                self.history.len(),
                missing
            ));
            response
                .records
                .last_mut()
                .expect("record")
                .released
                .retain(|ticket| !missing.contains(ticket));
            response
                .observation
                .outbox
                .retain(|w| !missing.contains(&w.identity.ticket));
            response
                .observation
                .capabilities
                .retain(|v| !missing.contains(&v.work.identity.ticket));
        }
        // RequestOut is a host queue admission, not transmission. Ordered
        // requests remain with the inert carrier until the witness's key
        // barrier opens; the carrier executes no external work while waiting.
        if self.waiting.len() > response.observation.held.len() {
            self.mismatches
                .push("Runner admitted work with no corresponding accepted intent.".into());
        }
        if !self.mismatches.is_empty() {
            response.verdict = Verdict::AppRefused;
        }
    }

    fn project(&mut self, response: &mut Response, old: &State) {
        let actual = self
            .runner
            .as_ref()
            .map(Subject::state)
            .unwrap_or_else(|| old.clone());
        response.observation.state = actual.clone();
        response.observation.revision = self.observation.revision + u64::from(actual != *old);
        self.observation = response.observation.clone();
    }
}

impl<S: Subject> DoorSubject for RunnerSubject<S> {
    fn step(&mut self, command: Command) -> Response {
        self.can_step(&command)
            .unwrap_or_else(|reason| panic!("{reason}"));
        self.actual_releases.clear();
        let before = self.observation.clone();
        let mut response = self.ledger.step(command.clone());
        // Posting and its FIFO are the host's job. The witness supplies owned
        // admission records; every runnable action still executes real code.
        for (index, waited) in response.waited.iter_mut().enumerate() {
            let (_, action) = before.queued[index];
            let old = self.observation.state.clone();
            let accepted = self.settle_action(action, waited.verdict == Verdict::CommitRefused);
            if accepted && waited.verdict != Verdict::Accepted {
                waited.verdict = Verdict::Accepted;
            }
            if !accepted && waited.verdict == Verdict::Accepted {
                waited.verdict = Verdict::AppRefused;
            }
            self.releases(waited, &self.observation.clone());
            self.project(waited, &old);
            waited
                .records
                .last_mut()
                .expect("waited witness record")
                .verdict = waited.verdict;
        }
        let action = match &command {
            Command::Drain
                if matches!(
                    response.verdict,
                    Verdict::Accepted | Verdict::CommitRefused | Verdict::AppRefused
                ) =>
            {
                before.queued.first().map(|(_, action)| *action)
            }
            Command::Call {
                call: Call::Sync(_),
                action,
                ..
            } if matches!(
                response.verdict,
                Verdict::Accepted | Verdict::CommitRefused | Verdict::AppRefused
            ) =>
            {
                Some(*action)
            }
            _ => None,
        };
        if let Some(action) = action {
            let accepted = self.settle_action(action, response.verdict == Verdict::CommitRefused);
            if accepted && response.verdict != Verdict::Accepted {
                response.verdict = Verdict::Accepted;
            }
            if !accepted && response.verdict == Verdict::Accepted {
                response.verdict = Verdict::AppRefused;
            }
        }
        match &command {
            Command::Deliver { ticket, completion } => {
                if let (Some((session, raw)), Some(r)) =
                    (self.bindings.get(ticket), self.runner.as_mut())
                {
                    let delivery = r.deliver_work(raw, *completion, before.refuse_next);
                    if let Some(delivery) = delivery {
                        response.verdict =
                            delivery_verdict(delivery, &before, *ticket, *session == self.session);
                    }
                    // The witness spends a refused completion; a runner that
                    // still holds it left it deliverable, which the law refuses.
                    let find = |o: &Observation| {
                        o.capabilities
                            .iter()
                            .position(|v| v.work.identity.ticket == *ticket)
                    };
                    if matches!(
                        delivery,
                        Some(Delivery::Reported(
                            Verdict::CommitRefused | Verdict::ReplyRefused
                        ))
                    ) && raw.held(r)
                        && let (Some(i), Some(j)) = (find(&response.observation), find(&before))
                    {
                        response.observation.capabilities[i] = before.capabilities[j].clone();
                    }
                }
            }
            Command::Drop(ticket) if response.verdict == Verdict::Dropped => {
                if let (Some((_, raw)), Some(r)) =
                    (self.bindings.remove(ticket), self.runner.as_mut())
                {
                    match raw.raw() {
                        RawWork::Request(ticket) | RawWork::Subscription { ticket, .. } => {
                            if let Some((name, _)) =
                                r.pending().into_iter().find(|(_, t)| t == ticket)
                            {
                                let action = match name.as_str() {
                                    "primary" => "cancelPrimary",
                                    "secondary" => "cancelSecondary",
                                    "again" => "cancelAgain",
                                    _ => panic!("fixture cancellation needs a declared target"),
                                };
                                r.act(action, vec![]).expect("cancel native request");
                                assert!(
                                    !r.holds(*ticket),
                                    "cancellation forgets the native ticket"
                                );
                            }
                        }
                        RawWork::Timer { .. } if raw.held(r) => {
                            r.act("disarm", vec![]).expect("disarm native task");
                            assert!(
                                r.timer().map(|(due, _)| due).is_none(),
                                "cancellation disarms the native task"
                            );
                        }
                        _ => {}
                    }
                }
            }
            Command::Create {
                kind: OwnerKind::Argument,
                ..
            } if response.verdict == Verdict::Accepted && self.mounted_owner.is_none() => {
                self.mounted_owner = response.observation.owners.last().map(|o| o.id);
            }
            Command::Retire(_) | Command::Life { .. } if response.verdict == Verdict::Accepted => {
                if let Some(owner) = self.mounted_owner {
                    let was_live = owner_refusal(&before, owner).is_none();
                    let live = owner_refusal(&response.observation, owner).is_none();
                    if was_live != live
                        && let Some(r) = self.runner.as_mut()
                    {
                        r.act(if live { "activate" } else { "retire" }, vec![])
                            .expect("change the requesting owner's view lifetime");
                    }
                }
            }
            Command::Reload if response.verdict == Verdict::Accepted => {
                let r = self.runner.take().expect("live runner");
                self.replaced();
                self.runner = Some(r.reload(&self.prepared));
            }
            Command::End if response.verdict == Verdict::Accepted => {
                self.replaced();
                self.mounted_owner = None;
                self.stored = self.runner.take().expect("live runner").stored();
            }
            Command::Restore if response.verdict == Verdict::Accepted => {
                self.replaced();
                self.runner = Some(S::boot(&self.prepared, self.stored.clone()));
                self.session += 1;
            }
            Command::RestoreFrom(_) => {
                self.mismatches
                    .push("Runner has no durable-operation checkpoint import API.".into());
            }
            _ => {}
        }
        self.releases(&mut response, &self.observation.clone());
        let old = self.observation.state.clone();
        self.project(&mut response, &old);
        let record = response
            .records
            .last_mut()
            .expect("every witness input has a record");
        record.verdict = response.verdict;
        record.waited = response
            .waited
            .iter()
            .flat_map(|r| r.records.clone())
            .collect();
        self.trace.push(record.clone());
        self.history.push(command);
        response
    }
    fn observe(&self) -> Observation {
        self.observation.clone()
    }
    fn records(&self) -> Vec<Record> {
        self.trace.clone()
    }
    fn state_key(&self) -> Vec<u8> {
        if self.prepared.app == Fixture::Counter {
            // This app has no resource, mutation or task. Its private numeric
            // slot, mounted flag and host admission ledger determine every
            // future observation; node allocation ids never cross the door.
            return format!(
                "{:?}|{:?}",
                self.ledger.state_key(),
                self.runner.as_ref().map(Subject::key)
            )
            .into_bytes();
        }
        // The public runner has no complete future-state snapshot. Keeping the
        // entire reconstructing prefix prevents unsound state merging.
        Schedule {
            scenario: self.prepared.app as u16,
            seed: 0,
            commands: self.history.clone(),
        }
        .to_text()
        .into_bytes()
    }
}

#[cfg(test)]
#[path = "../tests/regression/adapter.rs"]
mod regression;
