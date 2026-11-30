use exact_model::fixtures::Fixture;
use exact_model::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Default)]
struct States {
    buckets: BTreeMap<u64, BTreeSet<Vec<u8>>>,
    count: usize,
}

impl States {
    fn insert(&mut self, bytes: Vec<u8>) -> bool {
        let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
        let inserted = self.buckets.entry(hash).or_default().insert(bytes);
        self.count += usize::from(inserted);
        inserted
    }
    fn len(&self) -> usize {
        self.count
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    RetiredOwner,
    StaleGeneration,
    SessionIsolation,
    Suspension,
    OneShot,
    SubscriptionOrder,
    RefusedCheckpoint,
    AcceptedEffects,
    Later,
    DurableOnceOrUnknown,
    PressEquivalence,
    RecordReplay,
    FreshEvaluation,
    Cancellation,
    NetworkOrder,
    NoopRevision,
    App,
    CommitVerdict,
    QueuedLifetime,
    TransportLiveness,
    RequestIssue,
    TicketVerdict,
    ReloadCancellation,
    SynchronousOrder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub law: Law,
    pub detail: String,
    pub schedule: Schedule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exploration {
    pub states: usize,
    pub transitions: usize,
    pub bound: usize,
    pub failure: Option<Failure>,
}

fn fail(law: Law, detail: &str) -> Result<(), (Law, String)> {
    Err((law, detail.into()))
}

fn active(o: &Observation, mut owner: OwnerId) -> Result<(), Verdict> {
    loop {
        let Some(row) = o.owners.iter().find(|o| o.id == owner) else {
            return Err(Verdict::OwnerGone);
        };
        match row.life {
            Life::Retired => return Err(Verdict::OwnerGone),
            Life::HiddenPaused => return Err(Verdict::OwnerPaused),
            Life::Inactive => return Err(Verdict::OwnerInactive),
            _ => {}
        }
        match row.parent {
            Some(parent) => owner = parent,
            None => return Ok(()),
        }
    }
}

fn check(
    before: &Observation,
    command: &Command,
    response: &Response,
    app: Fixture,
) -> Result<(), (Law, String)> {
    let mut current = before.clone();
    if matches!(
        command,
        Command::Call {
            call: Call::Sync(_),
            ..
        }
    ) && response.verdict != Verdict::Queued
        && response.verdict != Verdict::QueueFull
        && !before.ended
        && !before.suspended
        && before
            .queued
            .iter()
            .all(|(owner, _)| active(before, *owner).is_ok())
        && response.waited.len() != before.queued.len()
    {
        return fail(
            Law::SynchronousOrder,
            "A synchronous member did not drain its runnable prefix.",
        );
    }
    let waited_records: Vec<_> = response
        .waited
        .iter()
        .flat_map(|r| r.records.clone())
        .collect();
    if response
        .records
        .last()
        .is_none_or(|r| r.waited != waited_records)
    {
        return fail(
            Law::RecordReplay,
            "The wait chain differs from the turn record.",
        );
    }
    for waited in &response.waited {
        if current.queued.is_empty() {
            return fail(
                Law::QueuedLifetime,
                "A synchronous call invented earlier input.",
            );
        }
        check(&current, &Command::Drain, waited, app)?;
        current = waited.observation.clone();
    }
    check_turn(&current, command, response, app)
}

fn check_turn(
    before: &Observation,
    command: &Command,
    response: &Response,
    app: Fixture,
) -> Result<(), (Law, String)> {
    let after = &response.observation;
    let Some(record) = response.records.last() else {
        return fail(Law::RecordReplay, "Input has no record.");
    };
    if record.input != *command || record.verdict != response.verdict {
        return fail(
            Law::RecordReplay,
            "Record disagrees with the input or verdict.",
        );
    }
    // This invariant is checked at every boundary, including the ended world.
    if after.capabilities.iter().any(|v| {
        v.transport_pending
            && (v.work.identity.session() != after.session
                || (after.ended && v.work.identity.class() == Class::Ui))
    }) {
        return fail(
            Law::TransportLiveness,
            "An ordering barrier has no ticket that can finish it.",
        );
    }
    for owner in &before.owners {
        if owner.life == Life::Retired
            && after
                .owners
                .iter()
                .any(|o| o.id == owner.id && o.life != Life::Retired)
        {
            return fail(Law::RetiredOwner, "A retired identity was revived.");
        }
    }
    if *command == Command::Drain
        && !before.suspended
        && !before.ended
        && let Some((owner, _)) = before.queued.first()
        && active(before, *owner) == Err(Verdict::OwnerPaused)
        && before.queued != after.queued
    {
        return fail(Law::QueuedLifetime, "A paused queued call was lost.");
    }
    if !matches!(command, Command::RestoreFrom(_)) && !after.outbox.starts_with(&before.outbox) {
        return fail(
            Law::AcceptedEffects,
            "The release ledger lost or rewrote issued work.",
        );
    }
    for work in after.outbox.iter().skip(before.outbox.len()) {
        if work.identity.class() == Class::Ui
            && active(after, work.identity.owner()) == Err(Verdict::OwnerPaused)
        {
            return fail(Law::QueuedLifetime, "Paused held work escaped.");
        }
        if let Ordering::Read(key) | Ordering::Send(key) = work.intent.ordering
            && after.capabilities.iter().any(|v| {
                v.work.operation < work.operation
                    && v.transport_pending
                    && v.work.intent.ordering == Ordering::Send(key)
            })
        {
            return fail(
                Law::NetworkOrder,
                "Conflicting work escaped before the earlier send finished.",
            );
        }
    }
    if *command == Command::Reload
        && !before.ended
        && after
            .held
            .iter()
            .any(|h| !matches!(h.intent.kind, Kind::Durable(_)))
    {
        return fail(
            Law::StaleGeneration,
            "Reload retained unissued UI work from the old generation.",
        );
    }
    let expected_cancelled = if *command == Command::Reload && !before.ended {
        before
            .held
            .iter()
            .filter(|h| !matches!(h.intent.kind, Kind::Durable(_)))
            .map(|h| h.operation)
            .collect::<Vec<_>>()
    } else {
        vec![]
    };
    if record.cancelled != expected_cancelled {
        return fail(
            Law::ReloadCancellation,
            "Reload did not record exactly its held UI cancellations.",
        );
    }
    for old in &before.requests {
        if old.outcome != Outcome::Pending
            && after
                .requests
                .iter()
                .any(|r| r.operation == old.operation && r.outcome != old.outcome)
        {
            return fail(Law::DurableOnceOrUnknown, "A terminal outcome changed.");
        }
    }
    if let Command::ForeignDelivery { session, .. } = command {
        let expected = if *session == before.session {
            Verdict::UnknownCapability
        } else {
            Verdict::WrongSession
        };
        if response.verdict != expected || before != after {
            return fail(
                Law::SessionIsolation,
                "Foreign authority was not rejected without changing the session.",
            );
        }
    }
    let mut delivery_admitted = false;
    if let Command::Deliver { ticket, .. } | Command::Drop(ticket) = command {
        let completion = match command {
            Command::Deliver { completion, .. } => Some(completion),
            _ => None,
        };
        let view = before
            .capabilities
            .iter()
            .find(|v| v.work.identity.ticket() == *ticket);
        let expected = if let Some(view) = view {
            let c = &view.work.identity;
            if c.session() != before.session {
                Some((Verdict::WrongSession, Law::SessionIsolation))
            } else if c.class() == Class::Ui && c.generation() != before.generation {
                Some((Verdict::StaleGeneration, Law::StaleGeneration))
            } else if before.ended {
                Some((Verdict::Ended, Law::SessionIsolation))
            } else if before.suspended {
                Some((Verdict::Suspended, Law::Suspension))
            } else if let Err(v) = active(before, c.owner()) {
                Some((v, Law::RetiredOwner))
            } else if view.status == Status::Consumed {
                Some((Verdict::Consumed, Law::OneShot))
            } else if view.status == Status::Cancelled {
                Some((Verdict::Cancelled, Law::Cancellation))
            } else if matches!(view.status, Status::Pending { next } if completion.is_some_and(|c| next != c.sequence))
            {
                Some((Verdict::OutOfOrder, Law::SubscriptionOrder))
            } else {
                None
            }
        } else {
            Some((Verdict::UnknownCapability, Law::SessionIsolation))
        };
        delivery_admitted = expected.is_none();
        if let Some((verdict, law)) = expected {
            if response.verdict != verdict {
                return fail(
                    if completion.is_none()
                        && response.verdict == Verdict::Consumed
                        && view.is_some_and(|v| v.status != Status::Consumed)
                    {
                        Law::TicketVerdict
                    } else {
                        law
                    },
                    "The door did not return its required refusal.",
                );
            }
            let stale_transport = matches!(
                verdict,
                Verdict::StaleGeneration
                    | Verdict::OwnerGone
                    | Verdict::OwnerInactive
                    | Verdict::Cancelled
            ) && view.is_some_and(|v| v.transport_pending);
            if stale_transport
                && after
                    .capabilities
                    .iter()
                    .find(|v| v.work.identity.ticket() == *ticket)
                    .is_none_or(|v| v.transport_pending)
            {
                return fail(
                    Law::NetworkOrder,
                    "Stale transport left an ordering barrier.",
                );
            }
            if before.requests.iter().any(|r| {
                after
                    .requests
                    .iter()
                    .find(|a| a.operation == r.operation)
                    .is_none_or(|a| a.accepted != r.accepted)
            }) {
                return fail(law, "A refused continuation changed accepted replies.");
            }
            if before.state != after.state
                || before.revision != after.revision
                || (!stale_transport
                    && (before.capabilities != after.capabilities
                        || before.outbox != after.outbox
                        || before.held != after.held
                        || before.requests != after.requests))
            {
                // RefusedCheckpoint's first case: a refusal at the door consumes nothing.
                return fail(
                    Law::RefusedCheckpoint,
                    "A refusal at the door changed the session.",
                );
            }
        }
    }
    if let Command::Drop(ticket) = command
        && delivery_admitted
        && (response.verdict != Verdict::Dropped
            || before.state != after.state
            || before.revision != after.revision
            || after
                .capabilities
                .iter()
                .find(|v| v.work.identity.ticket() == *ticket)
                .is_none_or(|v| v.transport_pending || v.status != Status::Cancelled))
    {
        return fail(
            Law::TicketVerdict,
            "Drop did not close admitted transport without running a continuation.",
        );
    }
    // The second case (LLP 1172.005 E12): a completion the door admitted whose
    // commit is refused is spent, a subscription's included, and its request
    // reports the cause. Only work an earlier commit held behind its finished
    // transport is released; the refused turn's own state and effects are not.
    let spent = match command {
        Command::Deliver { ticket, .. }
            if delivery_admitted && response.verdict != Verdict::Accepted =>
        {
            Some(*ticket)
        }
        _ => None,
    };
    if spent.is_some() || response.verdict == Verdict::CommitRefused {
        let released = after.outbox.get(before.outbox.len()..).unwrap_or_default();
        let freed = |op: u64| spent.is_some() && released.iter().any(|w| w.operation == op);
        let mut expected = before.clone();
        let find = |o: &Observation| {
            o.capabilities
                .iter()
                .position(|v| Some(v.work.identity.ticket()) == spent)
        };
        if let Some(i) = find(&expected) {
            let v = &mut expected.capabilities[i];
            (v.status, v.transport_pending) = (Status::Consumed, false);
            if find(after).map(|j| &after.capabilities[j]) != Some(v) {
                return fail(
                    Law::RefusedCheckpoint,
                    "A refused commit left its completion deliverable.",
                );
            }
            let op = v.work.operation;
            for r in expected.requests.iter_mut().filter(|r| r.operation == op) {
                r.outcome = Outcome::Refused(response.verdict);
            }
        }
        expected.held.retain(|h| !freed(h.operation));
        let kept = |o: &Observation| {
            let caps = o.capabilities.iter().filter(|v| !freed(v.work.operation));
            let requests = o.requests.iter().filter(|r| !freed(r.operation));
            (
                caps.cloned().collect::<Vec<_>>(),
                requests.cloned().collect::<Vec<_>>(),
            )
        };
        if (&expected.state, expected.revision, &expected.held)
            != (&after.state, after.revision, &after.held)
            || kept(&expected) != kept(after)
            || !after.outbox.starts_with(&before.outbox)
            || released.iter().any(|w| !freed(w.operation))
            || record.released.len() != released.len()
        {
            return fail(
                Law::RefusedCheckpoint,
                "A refused commit changed its checkpoint or hid its cause.",
            );
        }
    }

    let input = match command {
        Command::Call {
            call: Call::Sync(_),
            owner,
            action,
        } if response.verdict != Verdict::Queued
            && before.queued.is_empty()
            && !before.suspended
            && !before.ended
            && active(before, *owner).is_ok() =>
        {
            Some(Input::Action {
                owner: *owner,
                action: *action,
            })
        }
        Command::Drain if !before.suspended && !before.ended => before
            .queued
            .first()
            .filter(|(owner, _)| active(before, *owner).is_ok())
            .map(|(owner, action)| Input::Action {
                owner: *owner,
                action: *action,
            }),
        Command::Deliver { ticket, completion } if delivery_admitted => before
            .capabilities
            .iter()
            .find(|v| v.work.identity.ticket() == *ticket)
            .map(|v| Input::Completion {
                owner: v.work.identity.owner(),
                handler: v.work.intent.handler,
                completion: *completion,
            }),
        _ => None,
    };
    if let Some(input) = input {
        let mut reads = Reads::new(&before.state);
        let proposal = app.propose(input, &mut reads);
        if reads.finish() != record.reads {
            return fail(
                Law::FreshEvaluation,
                "Recorded reads differ from a fresh evaluation.",
            );
        }
        if let Ok(proposal) = proposal {
            let expected_verdict = if before.refuse_next {
                Verdict::CommitRefused
            } else {
                Verdict::Accepted
            };
            if response.verdict != expected_verdict {
                return fail(
                    Law::CommitVerdict,
                    "A valid turn has the wrong commit verdict.",
                );
            }
            if record.proposal != proposal {
                return fail(
                    Law::FreshEvaluation,
                    "Proposal differs from fresh evaluation.",
                );
            }
            if response.verdict == Verdict::Accepted {
                let mut expected = before.state.clone();
                for write in &proposal.writes {
                    expected.insert(write.key, write.value);
                }
                if expected != after.state {
                    return fail(
                        Law::Later,
                        "Committed state differs from this turn's delta.",
                    );
                }
                let revision = before.revision + u64::from(expected != before.state);
                if after.revision != revision {
                    return fail(Law::NoopRevision, "Revision did not follow changed state.");
                }
                let mut expected: Vec<_> = before.held.iter().map(|h| h.intent.clone()).collect();
                expected.extend(proposal.effects.into_iter().map(|mut i| {
                    if matches!(i.kind, Kind::Durable(_)) {
                        i.owner = 0;
                    }
                    i
                }));
                let mut actual: Vec<_> = after.outbox[before.outbox.len()..]
                    .iter()
                    .map(|w| (w.operation, w.intent.clone()))
                    .collect();
                actual.extend(after.held.iter().map(|h| (h.operation, h.intent.clone())));
                actual.sort_by_key(|(op, _)| *op);
                if expected != actual.into_iter().map(|(_, i)| i).collect::<Vec<_>>() {
                    return fail(
                        Law::AcceptedEffects,
                        "Accepted intents were neither held nor issued exactly once.",
                    );
                }
            }
        } else if response.verdict != Verdict::AppRefused {
            return fail(Law::FreshEvaluation, "The app refusal was not preserved.");
        }
    }
    if response.verdict != Verdict::Accepted
        && spent.is_none()
        && !record.released.is_empty()
        && !matches!(
            response.verdict,
            Verdict::StaleGeneration
                | Verdict::OwnerGone
                | Verdict::OwnerInactive
                | Verdict::Cancelled
                | Verdict::Dropped
        )
    {
        return fail(Law::AcceptedEffects, "Work was released before acceptance.");
    }
    let mut tickets = BTreeSet::new();
    for work in &after.outbox {
        if !tickets.insert(work.identity.ticket()) {
            return fail(Law::AcceptedEffects, "An effect was released twice.");
        }
        if !after.capabilities.iter().any(|v| v.work == *work) {
            return fail(Law::AcceptedEffects, "Released work has no capability.");
        }
    }
    for request in &after.requests {
        let Some(view) = after
            .capabilities
            .iter()
            .find(|v| v.work.operation == request.operation)
        else {
            if after.held.iter().any(|h| h.operation == request.operation)
                || request.outcome == Outcome::Unknown
            {
                continue;
            }
            return fail(
                Law::AcceptedEffects,
                "Request has neither held nor issued work.",
            );
        };
        match view.work.identity.kind() {
            Kind::Subscription => {
                if request
                    .accepted
                    .iter()
                    .enumerate()
                    .any(|(i, c)| c.sequence != i as u64)
                {
                    return fail(
                        Law::SubscriptionOrder,
                        "Subscription applied a noncontiguous sequence.",
                    );
                }
            }
            _ if request.accepted.len() > 1 => {
                return fail(Law::OneShot, "A logical one-shot applied more than once.");
            }
            _ => {}
        }
        if matches!(view.work.identity.kind(), Kind::Durable(_))
            && response.verdict == Verdict::Accepted
            && *command == Command::Restore
        {
            let old = before
                .requests
                .iter()
                .find(|r| r.operation == request.operation)
                .expect("restored request");
            let attempts: Vec<_> = after
                .capabilities
                .iter()
                .filter(|v| {
                    v.work.operation == request.operation
                        && matches!(v.status, Status::Pending { .. })
                })
                .collect();
            if attempts.len() > 1
                || attempts
                    .iter()
                    .any(|v| v.work.identity.session() != after.session)
            {
                return fail(
                    Law::DurableOnceOrUnknown,
                    "Recovery left an obsolete attempt live.",
                );
            }
            match old.outcome {
                Outcome::Landed(_) | Outcome::Refused(_)
                    if old.outcome != request.outcome
                        || old.tickets != request.tickets
                        || old.accepted != request.accepted =>
                {
                    return fail(
                        Law::DurableOnceOrUnknown,
                        "Recovery reissued an acknowledged operation.",
                    );
                }
                Outcome::Pending
                    if request.outcome == Outcome::Pending
                        && !after.held.iter().any(|h| h.operation == request.operation)
                        && !after.capabilities.iter().any(|v| {
                            v.work.operation == request.operation
                                && v.work.identity.session() == after.session
                                && matches!(v.status, Status::Pending { .. })
                        }) =>
                {
                    return fail(
                        Law::DurableOnceOrUnknown,
                        "Recovery silently lost a pending operation.",
                    );
                }
                _ => {}
            }
        }
    }
    if *command == Command::Restore && response.verdict == Verdict::Accepted {
        for old in &before.held {
            if matches!(old.intent.kind, Kind::Durable(_))
                && !after.held.iter().any(|h| h.operation == old.operation)
                && !after.capabilities.iter().any(|v| {
                    v.work.operation == old.operation
                        && v.work.identity.session() == after.session
                        && v.transport_pending
                })
                && !after
                    .requests
                    .iter()
                    .any(|r| r.operation == old.operation && r.outcome == Outcome::Unknown)
            {
                return fail(
                    Law::DurableOnceOrUnknown,
                    "Recovery lost held durable work.",
                );
            }
        }
    }
    if *command == Command::Restore && response.verdict == Verdict::Accepted {
        let mut expected = app.initial();
        for key in app.durable_keys() {
            expected.insert(key, before.state[&key]);
        }
        if after.state != expected {
            return fail(
                Law::DurableOnceOrUnknown,
                "Restoration lost acknowledged durable state.",
            );
        }
    }
    let cancelling = match command {
        Command::Retire(id)
        | Command::Life {
            owner: id,
            life: Life::Inactive | Life::Retired,
        } => Some(*id),
        _ => None,
    };
    if let Some(id) = cancelling
        && response.verdict == Verdict::Accepted
    {
        let mut affected = BTreeSet::from([id]);
        for _ in 0..before.owners.len() {
            for owner in &before.owners {
                if owner.parent.is_some_and(|p| affected.contains(&p)) {
                    affected.insert(owner.id);
                }
            }
        }
        if after.held.iter().any(|h| {
            !matches!(h.intent.kind, Kind::Durable(_)) && affected.contains(&h.intent.owner)
        }) {
            return fail(Law::Cancellation, "Cancellation left held work.");
        }
        if after
            .queued
            .iter()
            .any(|(owner, _)| affected.contains(owner))
        {
            return fail(Law::QueuedLifetime, "Cancellation left a queued call.");
        }
        for view in &after.capabilities {
            if view.work.identity.class() == Class::Ui
                && affected.contains(&view.work.identity.owner())
                && matches!(view.status, Status::Pending { .. })
            {
                return fail(
                    Law::Cancellation,
                    "Cancellation left continuation authority.",
                );
            }
        }
    }
    app.laws(after.state.clone())
        .map_err(|message| (Law::App, message))?;
    Ok(())
}

fn raw<S: DoorSubject>(mut subject: S, commands: &[Command]) -> S {
    for c in commands {
        subject.step(c.clone());
    }
    subject
}

fn released_in(record: &Record, ticket: Ticket) -> bool {
    record.released.contains(&ticket) || record.waited.iter().any(|r| released_in(r, ticket))
}

fn check_record_replay<S: DoorSubject>(
    factory: &impl Fn(PressMode) -> S,
    subject: &S,
) -> Result<(), (Law, String)> {
    let records = subject.records();
    let text = trace_text(&records);
    let parsed = parse_trace(&text).map_err(|e| (Law::RecordReplay, e))?;
    if parsed != records {
        return fail(Law::RecordReplay, "Trace round-trip changed its records.");
    }
    let observation = subject.observe();
    for request in &observation.requests {
        if let Some(ticket) = request.tickets.last()
            && records
                .get(request.issued_turn as usize)
                .is_none_or(|r| !released_in(r, *ticket))
        {
            return fail(
                Law::RequestIssue,
                "A request's latest ticket is absent from its issuing record.",
            );
        }
    }
    let commands: Vec<_> = parsed.into_iter().map(|r| r.input).collect();
    let rerun = raw(factory(PressMode::Posted), &commands);
    if text != trace_text(&rerun.records())
        || observation != rerun.observe()
        || !parse_requests(&request_text(&observation.requests))
            .is_ok_and(|r| r == observation.requests)
    {
        return fail(
            Law::RecordReplay,
            "Decoded trace inputs did not reproduce the trace and observations.",
        );
    }
    Ok(())
}

/// Run a complete serializable schedule, checking each boundary, record replay,
/// declared persistence and the app's own laws.
pub fn replay<S: DoorSubject>(
    factory: &impl Fn(PressMode) -> S,
    schedule: &Schedule,
) -> Option<Failure> {
    let app = match Fixture::from_id(schedule.scenario) {
        Ok(app) => app,
        Err(detail) => {
            return Some(Failure {
                law: Law::App,
                detail,
                schedule: schedule.clone(),
            });
        }
    };
    let mut subject = factory(PressMode::Posted);
    let mut persisted = None;
    for (index, command) in schedule.commands.iter().enumerate() {
        if matches!(
            command,
            Command::Call {
                call: Call::Sync(SyncCall::Press),
                ..
            }
        ) && press_differs(factory, &schedule.commands[..index], command)
        {
            return Some(Failure {
                law: Law::PressEquivalence,
                detail: "A settled press differs by mode.".into(),
                schedule: Schedule {
                    commands: schedule.commands[..=index].to_vec(),
                    ..schedule.clone()
                },
            });
        }
        let before = subject.observe();
        let response = subject.step(command.clone());
        let failure = check(&before, command, &response, app).err();
        if *command == Command::End && response.verdict == Verdict::Accepted {
            persisted = Some(
                app.durable_keys()
                    .into_iter()
                    .map(|k| (k, before.state[&k]))
                    .collect::<State>(),
            );
        }
        if let Some((law, detail)) = failure {
            return Some(Failure {
                law,
                detail,
                schedule: Schedule {
                    commands: schedule.commands[..=index].to_vec(),
                    ..schedule.clone()
                },
            });
        }
        if *command == Command::Restore && response.verdict == Verdict::Accepted {
            let mut expected = app.initial();
            if let Some(saved) = &persisted {
                expected.extend(saved.clone());
            }
            if expected != response.observation.state {
                return Some(Failure {
                    law: Law::DurableOnceOrUnknown,
                    detail: "Restoration lost acknowledged durable state.".into(),
                    schedule: schedule.clone(),
                });
            }
        }
    }
    if let Err((law, detail)) = check_record_replay(factory, &subject) {
        return Some(Failure {
            law,
            detail,
            schedule: schedule.clone(),
        });
    }
    None
}

/// Delete commands until no single deletion preserves the same failing law.
/// This is 1-minimal; no claim of a globally shortest counterexample is made.
pub fn shrink<S: DoorSubject>(factory: &impl Fn(PressMode) -> S, mut failure: Failure) -> Failure {
    let mut index = 0;
    while index < failure.schedule.commands.len() {
        let mut candidate = failure.schedule.clone();
        candidate.commands.remove(index);
        if let Some(smaller) = replay(factory, &candidate).filter(|f| f.law == failure.law) {
            failure = smaller;
            index = 0;
        } else {
            index += 1;
        }
    }
    failure
}

/// The finite alphabet: data answers {1, -1, failure 503}, sequences {0,1,2};
/// all issued tickets remain available for duplicates and stale delivery.
pub fn alphabet(observation: &Observation, app: Fixture) -> Vec<Command> {
    let current = |kind, fallback| {
        observation
            .owners
            .iter()
            .rev()
            .find(|owner| owner.kind == kind && owner.life != Life::Retired)
            .map_or(fallback, |owner| owner.id)
    };
    let visit = current(OwnerKind::Visit, 1);
    let component = current(OwnerKind::Component, 2);
    let argument = current(OwnerKind::Argument, 3);
    let mut commands = vec![
        Command::Delay,
        Command::Drain,
        Command::Suspend,
        Command::Resume,
        Command::Reload,
        Command::RefuseNext,
        Command::End,
        Command::Restore,
        Command::ForeignDelivery {
            session: observation.session.wrapping_add(1000),
            ticket: 1,
            completion: Completion {
                sequence: 0,
                answer: Answer::Value(1),
            },
        },
        Command::Retire(visit),
        Command::Retire(argument),
        Command::Life {
            owner: argument,
            life: Life::HiddenPaused,
        },
        Command::Life {
            owner: argument,
            life: Life::Active,
        },
        Command::Life {
            owner: argument,
            life: Life::Inactive,
        },
        Command::Life {
            owner: argument,
            life: Life::HiddenKept,
        },
        Command::Create {
            parent: 0,
            kind: OwnerKind::Visit,
            key: 1,
        },
        Command::Create {
            parent: visit,
            kind: OwnerKind::Component,
            key: 2,
        },
        Command::Create {
            parent: component,
            kind: OwnerKind::Argument,
            key: 3,
        },
        Command::Call {
            call: Call::Posted,
            owner: argument,
            action: 0,
        },
        Command::Call {
            call: Call::Posted,
            owner: argument,
            action: 2,
        },
    ];
    if matches!(app, Fixture::MutationRefetch | Fixture::DurableOrdered) {
        commands.push(Command::Call {
            call: Call::Posted,
            owner: argument,
            action: 1,
        });
    }
    for owner in observation.owners.iter().filter(|o| {
        o.id != 0 && o.id != argument && matches!(app, Fixture::Timer | Fixture::Counter)
    }) {
        commands.push(Command::Retire(owner.id));
        for life in [
            Life::Inactive,
            Life::Active,
            Life::HiddenPaused,
            Life::HiddenKept,
        ] {
            commands.push(Command::Life {
                owner: owner.id,
                life,
            });
        }
    }
    if app == Fixture::Counter {
        for action in [3, 4] {
            commands.push(Command::Call {
                call: Call::Posted,
                owner: argument,
                action,
            });
        }
        commands.push(Command::Call {
            call: Call::Sync(SyncCall::Press),
            owner: argument,
            action: 0,
        });
    }
    for view in &observation.capabilities {
        let ticket = view.work.identity.ticket();
        commands.push(Command::Drop(ticket));
        let sequences: &[u64] = if view.work.identity.kind() == Kind::Subscription {
            &[0, 1, 2]
        } else {
            &[0]
        };
        for sequence in sequences {
            for answer in [Answer::Value(1), Answer::Value(-1), Answer::Failed(503)] {
                commands.push(Command::Deliver {
                    ticket,
                    completion: Completion {
                        sequence: *sequence,
                        answer,
                    },
                });
            }
        }
    }
    commands
}

fn press_differs<S: DoorSubject>(
    factory: &impl Fn(PressMode) -> S,
    prefix: &[Command],
    press: &Command,
) -> bool {
    let mut posted = raw(factory(PressMode::Posted), prefix);
    let mut sync = raw(factory(PressMode::Synchronous), prefix);
    let posted_response = posted.step(press.clone());
    let sync_response = sync.step(press.clone());
    if sync_response.verdict == Verdict::QueueFull {
        return true;
    }
    // Settling includes resume/reactivation; admission of a posted input that
    // met overload is retried after draining. Synchronous input is retained.
    if posted.observe().suspended {
        posted.step(Command::Resume);
    }
    if sync.observe().suspended {
        sync.step(Command::Resume);
    }
    for owner in posted
        .observe()
        .owners
        .iter()
        .filter(|o| o.life == Life::HiddenPaused)
    {
        let command = Command::Life {
            owner: owner.id,
            life: Life::Active,
        };
        posted.step(command.clone());
        sync.step(command);
    }
    let count = posted
        .observe()
        .queued
        .len()
        .max(sync.observe().queued.len());
    for _ in 0..count {
        posted.step(Command::Drain);
        sync.step(Command::Drain);
    }
    if posted_response.verdict == Verdict::QueueFull {
        posted.step(press.clone());
        posted.step(Command::Drain);
    }
    let mut posted_observation = posted.observe();
    let mut sync_observation = sync.observe();
    for request in &mut posted_observation.requests {
        request.issued_turn = 0;
    }
    for request in &mut sync_observation.requests {
        request.issued_turn = 0;
    }
    posted_observation != sync_observation
}

fn press_law<S: DoorSubject>(factory: &impl Fn(PressMode) -> S, app: Fixture) -> Option<Failure> {
    let press = Command::Call {
        call: Call::Sync(SyncCall::Press),
        owner: 3,
        action: 0,
    };
    press_differs(factory, &app.setup(), &press).then(|| Failure {
        law: Law::PressEquivalence,
        detail: "A settled press differs by mode.".into(),
        schedule: Schedule {
            scenario: app as u16,
            seed: 0,
            commands: [app.setup(), vec![press]].concat(),
        },
    })
}

/// Separate fixture roots keep long interruption histories inside the same
/// three-edge bound. Each root is checked and printed as part of a failure.
fn preludes(app: Fixture) -> Vec<Vec<Command>> {
    let setup = app.setup();
    let mut roots = vec![setup.clone()];
    if app == Fixture::Counter {
        roots.push(
            [
                setup.clone(),
                vec![
                    Command::Call {
                        call: Call::Posted,
                        owner: 3,
                        action: 4
                    };
                    8
                ],
            ]
            .concat(),
        );
    }
    if app == Fixture::Durable {
        roots.push(
            [
                setup.clone(),
                vec![Command::End, Command::Restore, Command::End],
            ]
            .concat(),
        );
        let checkpoint = raw(app.model(), &setup).into_durable();
        roots.push(vec![Command::RestoreFrom(Box::new(checkpoint))]);
    }
    if app == Fixture::DurableOrdered {
        roots.push(
            [
                setup.clone(),
                vec![
                    Command::Call {
                        call: Call::Posted,
                        owner: 3,
                        action: 1,
                    },
                    Command::Drain,
                    Command::End,
                ],
            ]
            .concat(),
        );
    }
    if app == Fixture::MutationRefetch {
        roots.push(
            [
                setup,
                vec![
                    Command::Reload,
                    Command::Call {
                        call: Call::Posted,
                        owner: 3,
                        action: 1,
                    },
                    Command::Drain,
                ],
            ]
            .concat(),
        );
    }
    roots
}

/// Breadth-first search hashes canonical bytes with fixed FNV-1a and keeps exact
/// bytes within each bucket: no hash collision can suppress a reachable state.
/// Every outgoing edge is checked even when its destination was seen before.
pub fn exhaustive<S: DoorSubject>(
    factory: &impl Fn(PressMode) -> S,
    app: Fixture,
    bound: usize,
) -> Exploration {
    let mut total = Exploration {
        states: 0,
        transitions: 0,
        bound,
        failure: None,
    };
    for prelude in preludes(app) {
        let result = exhaustive_from(factory, app, bound, prelude);
        total.states += result.states;
        total.transitions += result.transitions;
        if let Some(failure) = result.failure {
            total.bound = result.bound;
            total.failure = Some(failure);
            break;
        }
    }
    total
}

fn exhaustive_from<S: DoorSubject>(
    factory: &impl Fn(PressMode) -> S,
    app: Fixture,
    bound: usize,
    prelude: Vec<Command>,
) -> Exploration {
    let initial = Schedule {
        scenario: app as u16,
        seed: 0,
        commands: prelude.clone(),
    };
    if let Some(failure) = replay(factory, &initial) {
        return Exploration {
            states: 0,
            transitions: 0,
            bound: 0,
            failure: Some(shrink(factory, failure)),
        };
    }
    if let Some(failure) = press_law(factory, app) {
        return Exploration {
            states: 0,
            transitions: 0,
            bound: 0,
            failure: Some(shrink(factory, failure)),
        };
    }
    let root = raw(factory(PressMode::Posted), &prelude);
    let mut seen = States::default();
    seen.insert(root.state_key());
    let mut queue = VecDeque::from([(prelude, 0)]);
    let mut transitions = 0;
    while let Some((commands, depth)) = queue.pop_front() {
        if depth == bound {
            continue;
        }
        let subject = raw(factory(PressMode::Posted), &commands);
        let before = subject.observe();
        for command in alphabet(&before, app) {
            let mut subject = raw(factory(PressMode::Posted), &commands);
            let response = subject.step(command.clone());
            transitions += 1;
            let mut next = commands.clone();
            next.push(command.clone());
            let schedule = Schedule {
                scenario: app as u16,
                seed: 0,
                commands: next.clone(),
            };
            if matches!(
                command,
                Command::Call {
                    call: Call::Sync(SyncCall::Press),
                    ..
                }
            ) && press_differs(factory, &commands, &command)
            {
                return Exploration {
                    states: seen.len(),
                    transitions,
                    bound: depth + 1,
                    failure: Some(shrink(
                        factory,
                        Failure {
                            law: Law::PressEquivalence,
                            detail: "A press differs behind earlier input.".into(),
                            schedule,
                        },
                    )),
                };
            }
            if let Err((law, detail)) = check(&before, &command, &response, app) {
                let failure = shrink(
                    factory,
                    Failure {
                        law,
                        detail,
                        schedule,
                    },
                );
                return Exploration {
                    states: seen.len(),
                    transitions,
                    bound: depth + 1,
                    failure: Some(failure),
                };
            }
            // Check serialization and replay at the frontier too; deduplication
            // must never excuse a malformed record on a merged edge.
            if let Err((law, detail)) = check_record_replay(factory, &subject) {
                return Exploration {
                    states: seen.len(),
                    transitions,
                    bound: depth + 1,
                    failure: Some(shrink(
                        factory,
                        Failure {
                            law,
                            detail,
                            schedule,
                        },
                    )),
                };
            }
            if seen.insert(subject.state_key()) {
                queue.push_back((next, depth + 1));
            }
        }
    }
    Exploration {
        states: seen.len(),
        transitions,
        bound,
        failure: None,
    }
}

/// Fixed xorshift64* sequence; neither std's hashers nor machine time affect it.
pub fn random<S: DoorSubject>(
    factory: &impl Fn(PressMode) -> S,
    app: Fixture,
    seed: u64,
    steps: usize,
) -> Exploration {
    let mut rng = if seed == 0 { 0x9e3779b97f4a7c15 } else { seed };
    let mut subject = raw(factory(PressMode::Posted), &app.setup());
    let mut commands = app.setup();
    let mut seen = States::default();
    seen.insert(subject.state_key());
    for index in 0..steps {
        rng ^= rng >> 12;
        rng ^= rng << 25;
        rng ^= rng >> 27;
        let words = alphabet(&subject.observe(), app);
        let choice = rng.wrapping_mul(0x2545f4914f6cdd1d) % words.len() as u64;
        let command = words[choice as usize].clone();
        commands.push(command.clone());
        let before = subject.observe();
        let response = subject.step(command.clone());
        if let Err((law, detail)) = check(&before, &command, &response, app) {
            let failure = shrink(
                factory,
                Failure {
                    law,
                    detail,
                    schedule: Schedule {
                        scenario: app as u16,
                        seed,
                        commands,
                    },
                },
            );
            return Exploration {
                states: seen.len(),
                transitions: index + 1,
                bound: index + 1,
                failure: Some(failure),
            };
        }
        seen.insert(subject.state_key());
    }
    let failure = replay(
        factory,
        &Schedule {
            scenario: app as u16,
            seed,
            commands,
        },
    )
    .map(|failure| shrink(factory, failure));
    Exploration {
        states: seen.len(),
        transitions: steps,
        bound: steps,
        failure,
    }
}
