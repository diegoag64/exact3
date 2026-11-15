use crate::runtime::{self, Carrier, Prepared};
use exact_model::fixtures::Fixture;
use exact_model::*;
use exact_plan::Value;
use exact_runner::Runner;
use std::collections::{BTreeMap, VecDeque};

/// The reference model is a carrier ledger and proposal witness only.
/// Runner observations and transport release counts are checked independently.
pub struct RunnerSubject {
    prepared: Prepared,
    ledger: Model<Fixture>,
    runner: Option<Runner<Carrier>>,
    bindings: BTreeMap<Ticket, RawWork>,
    waiting: VecDeque<RawWork>,
    trace: Vec<Record>,
    observation: Observation,
    stored: Vec<(String, Vec<u8>)>,
    history: Vec<Command>,
    mismatches: Vec<String>,
    mounted_owner: Option<OwnerId>,
    timer_seen: Option<(u64, u64)>,
}

#[derive(Clone, Debug)]
enum RawWork {
    Request(u64),
    Timer { due: f64, serial: u64 },
}

impl RawWork {
    fn held(&self, runner: &Runner<Carrier>) -> bool {
        match self {
            Self::Request(ticket) => runner.holds(*ticket),
            Self::Timer { due, serial } => {
                runner.timer_due_ms() == Some(*due) && timer_serial(runner) == *serial
            }
        }
    }
}

fn timer_serial(r: &Runner<Carrier>) -> u64 {
    match r.slot("serial") {
        Some(Value::Number(serial)) => *serial as u64,
        _ => panic!("the timer fixture declares its instance serial"),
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

fn owner_live(observation: &Observation, mut owner: OwnerId) -> bool {
    loop {
        let Some(row) = observation.owners.iter().find(|row| row.id == owner) else {
            return false;
        };
        if !matches!(row.life, Life::Active | Life::HiddenKept) {
            return false;
        }
        match row.parent {
            Some(parent) => owner = parent,
            None => return true,
        }
    }
}

impl Prepared {
    pub fn subject(&self, mode: PressMode) -> RunnerSubject {
        let ledger = Model::new(self.app, 100, mode);
        let observation = ledger.observe();
        RunnerSubject {
            prepared: self.clone(),
            ledger,
            runner: Some(self.boot(vec![])),
            bindings: BTreeMap::new(),
            waiting: VecDeque::new(),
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

impl RunnerSubject {
    /// Release mismatches are evidence, never silently replaced with witness work.
    pub fn mismatches(&self) -> &[String] {
        &self.mismatches
    }

    pub fn can_step(&self, command: &Command) -> Result<(), crate::CannotTake> {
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
                    && self
                        .runner
                        .as_ref()
                        .is_some_and(|r| r.timer_due_ms().is_some()) =>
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
            } if !matches!(self.prepared.app, Fixture::Counter | Fixture::Timer)
                && self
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
                && owner_live(&self.observation, *owner) =>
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
                .timer_due_ms()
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
        let r = self.runner.as_mut().expect("a live session has a runner");
        if action == 0 && !refuse {
            let Some(key) = r.kernel().find_first_by_test_id("ask") else {
                return false;
            };
            let view = r
                .kernel()
                .node_by_key(key)
                .expect("attached fixture node")
                .id;
            r.dispatch(view, exact_runner::Event::Press).is_ok()
        } else {
            r.act(&format!("a{action}"), vec![Value::Bool(refuse)])
                .is_ok()
        }
    }

    fn releases(&mut self, response: &mut Response, before: &Observation) {
        let Some(r) = self.runner.as_mut() else {
            return;
        };
        self.waiting.extend(
            r.take_requests()
                .into_iter()
                .map(|r| RawWork::Request(r.ticket)),
        );
        if self.prepared.app == Fixture::Timer {
            let timer = r.timer_due_ms().map(|due| (due, timer_serial(r)));
            let identity = timer.map(|(due, serial)| (due.to_bits(), serial));
            if identity != self.timer_seen
                && let Some((due, serial)) = timer
            {
                self.waiting.push_back(RawWork::Timer { due, serial });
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
                self.bindings.insert(work.identity.ticket, raw);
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
            .map(runtime::state)
            .unwrap_or_else(|| old.clone());
        response.observation.state = actual.clone();
        response.observation.revision = self.observation.revision + u64::from(actual != *old);
        self.observation = response.observation.clone();
    }
}

impl DoorSubject for RunnerSubject {
    fn step(&mut self, command: Command) -> Response {
        self.can_step(&command)
            .unwrap_or_else(|reason| panic!("{reason}"));
        let before = self.observation.clone();
        let mut response = self.ledger.step(command.clone());
        // Posting and its FIFO are the host's job. The witness supplies owned
        // admission records; every runnable action still executes real code.
        for (index, waited) in response.waited.iter_mut().enumerate() {
            let (_, action) = before.queued[index];
            let old = self.observation.state.clone();
            let _accepted = self.settle_action(action, waited.verdict == Verdict::CommitRefused);
            self.releases(waited, &self.observation.clone());
            self.project(waited, &old);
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
                if let (Some(raw), Some(r)) = (self.bindings.get(ticket), self.runner.as_mut()) {
                    let (applied, refused) = match *raw {
                        RawWork::Request(raw_ticket) => {
                            runtime::deliver(r, raw_ticket, *completion, before.refuse_next)
                        }
                        RawWork::Timer { due, .. } => {
                            let live = raw.held(r);
                            let mut refused = false;
                            if live {
                                let (value, failed) = match completion.answer {
                                    Answer::Value(v) => (v, false),
                                    Answer::Failed(_) => (0, true),
                                };
                                r.act(
                                    "configure",
                                    vec![
                                        Value::Number(value as f64),
                                        Value::Bool(failed),
                                        Value::Bool(before.refuse_next),
                                    ],
                                )
                                .expect("configure timer");
                                refused = r.advance(due).is_err();
                                if refused {
                                    assert!(
                                        before.refuse_next,
                                        "only the injected timer commit may refuse"
                                    );
                                }
                                if refused {
                                    response.verdict = Verdict::CommitRefused;
                                }
                            }
                            (live, refused)
                        }
                    };
                    if applied {
                        response.verdict = if refused {
                            Verdict::CommitRefused
                        } else {
                            Verdict::Accepted
                        };
                    }
                    if refused
                        && let Some(view) = response
                            .observation
                            .capabilities
                            .iter_mut()
                            .find(|v| v.work.identity.ticket == *ticket)
                        && !raw.held(r)
                    {
                        view.status = Status::Consumed;
                        view.transport_pending = false;
                    }
                }
            }
            Command::Drop(ticket) if response.verdict == Verdict::Dropped => {
                if let (Some(raw), Some(r)) = (self.bindings.get(ticket), self.runner.as_mut()) {
                    match raw {
                        RawWork::Request(ticket) => {
                            if let Some((name, _)) =
                                r.pending().into_iter().find(|(_, t)| t == ticket)
                            {
                                let action = match name.as_str() {
                                    "primary" => "cancelPrimary",
                                    "secondary" => "cancelSecondary",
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
                                r.timer_due_ms().is_none(),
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
                    let was_live = owner_live(&before, owner);
                    let live = owner_live(&response.observation, owner);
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
                let carried = r.carry();
                self.replaced();
                self.runner = Some(self.prepared.reload(&carried));
            }
            Command::End if response.verdict == Verdict::Accepted => {
                self.replaced();
                self.mounted_owner = None;
                self.stored = self.runner.take().expect("live runner").store().snapshot();
            }
            Command::Restore if response.verdict == Verdict::Accepted => {
                self.replaced();
                self.runner = Some(self.prepared.boot(self.stored.clone()));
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
                self.runner.as_ref().map(|r| r.carry())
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
mod tests {
    use super::*;

    #[test]
    fn unpaired_runner_work_fails_the_checked_response() {
        for refuse in [false, true] {
            let prepared = Prepared::compile(Fixture::RetiredReply).unwrap();
            let mut subject = prepared.subject(PressMode::Posted);
            for command in Fixture::RetiredReply.setup() {
                subject.step(command);
            }
            subject
                .runner
                .as_mut()
                .unwrap()
                .act("a1", vec![Value::Bool(false)])
                .unwrap();
            if refuse {
                subject.step(Command::RefuseNext);
            }
            let response = subject.step(Command::Delay);
            assert!(!subject.mismatches.is_empty());
            assert_ne!(
                response.verdict,
                Verdict::Delayed,
                "unpaired work must affect the checked result"
            );
        }
    }
}

#[cfg(test)]
mod timer_identity_regression {
    use super::*;

    #[test]
    fn rearming_at_the_same_deadline_does_not_revive_the_old_instance() {
        let prepared = Prepared::compile(Fixture::Timer).unwrap();
        let mut subject = prepared.subject(PressMode::Posted);
        for command in Fixture::Timer.setup() {
            subject.step(command);
        }
        let old = subject.bindings[&1].clone();
        assert!(subject.settle_action(0, false));
        let runner = subject.runner.as_ref().unwrap();
        assert_eq!(runner.timer_due_ms(), Some(1.0));
        assert!(!old.held(runner));
    }
}

#[cfg(test)]
mod retained_timer_regression {
    use super::*;

    #[test]
    fn an_earlier_refused_timer_keeps_the_selected_firing_pending() {
        let mut prepared = Prepared::compile(Fixture::Timer).unwrap();
        let source = include_str!("../apps/timer.contract")
            .replace("after(1, fire)", "after(2, fire)")
            .replace("  state serial = 0", "  state blocking = false\n  state serial = 0")
            .replace("  task ticking", "  task blocker when armed and blocking key=serial\n    after(2, blockedFire)\n  task ticking")
            .replace("  action configure", "  action enableBlocker\n    blocking = true\n  action blockedFire\n    divisor = 0\n  action configure");
        prepared.plan = std::sync::Arc::new(contract::compile(&source).unwrap());
        let mut subject = prepared.subject(PressMode::Posted);
        for command in Fixture::Timer.setup() {
            subject.step(command);
        }
        subject.step(Command::RefuseNext);
        subject
            .runner
            .as_mut()
            .unwrap()
            .act("enableBlocker", vec![])
            .unwrap();
        let response = subject.step(Command::Deliver {
            ticket: 1,
            completion: Completion {
                sequence: 0,
                answer: Answer::Value(1),
            },
        });
        assert_eq!(subject.runner.as_ref().unwrap().timer_due_ms(), Some(2.0));
        assert_eq!(
            response.observation.capabilities[0].status,
            Status::Pending { next: 0 }
        );
    }
}
