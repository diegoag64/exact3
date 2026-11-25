use super::doors::{self, Displayed, Door, Frame, Kind, Stamp};
use super::*;
use crate::harness::Fixed;
use exact_engine_api::{Answered, Question};
use exact_engine_interim::{Linked, Links, DEFAULT_VIEWPORT, RECEIPTS, WALK};

const DELIVERY: &str = include_str!("../dialog-delivery.contract");
pub(super) const SESSION: u64 = 23;

fn engine(plan: &[u8], publish: exact_engine_interim::Publish) -> Interim {
    open(plan, publish, "/")
}

pub(super) fn open(plan: &[u8], publish: exact_engine_interim::Publish, url: &str) -> Interim {
    let engine = Interim::from_plan(
        plan,
        SESSION,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Linked(Links::ALL, publish),
    )
    .unwrap();
    selected(engine, url).0
}

pub(super) fn stamp(revision: &Revision) -> Acknowledgement {
    let h = revision.header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

fn apply_and_ack(engine: &mut Interim, shown: &mut Presented, commands: &[DialogCommand]) {
    let revision = engine.take_revision().unwrap().unwrap();
    shown.apply(&revision);
    shown.ack(engine, commands);
}

#[test]
fn reopen_rejects_the_previous_constructions_acknowledgement() {
    let plan = contract::compile(DELIVERY).unwrap().encode();
    let mut before = engine(&plan, RECEIPTS);
    let mut shown = Presented::new();
    apply_and_ack(&mut before, &mut shown, &[]);
    assert_eq!(press(&mut before, "mount"), Verdict::Accepted);
    let abandoned = stamp(&before.take_revision().unwrap().unwrap());
    drop(before);

    let mut after = engine(&plan, RECEIPTS);
    let mut shown = Presented::new();
    apply_and_ack(&mut after, &mut shown, &[]);
    assert_eq!(press(&mut after, "mount"), Verdict::Accepted);
    let target = node(&mut after, "confirm");
    let new = after.take_revision().unwrap().unwrap();
    assert_eq!(
        after.acknowledge_dialogs(abandoned),
        Err(Verdict::StaleGeneration),
        "I1: the old action's stamp must not acknowledge the new construction"
    );
    shown.apply(&new);
    shown.ack(&mut after, &[show(target)]);
}

#[test]
#[ignore = "awaits atomic refusal across the list-reveal document phases"]
fn reveal_resolves_the_dialog_in_the_resulting_document() {
    let plan = contract::compile(DELIVERY).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        let mut engine = engine(&plan, publish);
        let mut shown = Presented::new();
        apply_and_ack(&mut engine, &mut shown, &[]);
        assert_eq!(
            engine.sync(Question::Find {
                test_id: "row-dialog".into()
            }),
            Ok(Answered::Node(None)),
        );
        assert_eq!(
            press(&mut engine, "seek"),
            Verdict::Accepted,
            "I1: reveal and show"
        );
        let target = node(&mut engine, "row-dialog");
        apply_and_ack(&mut engine, &mut shown, &[show(target)]);
        assert_eq!(Some(shown.scene.tables()), engine.walk().unwrap());
    }
}

#[test]
#[ignore = "awaits preflighting the list window before a document commit"]
fn reveal_refuses_before_unmounting_a_show_target() {
    let plan = contract::compile(include_str!("../dialog-reveal-unmount.contract"))
        .unwrap()
        .encode();
    for publisher in [RECEIPTS, WALK] {
        let mut engine = engine(&plan, publisher);
        let mut shown = Presented::new();
        apply_and_ack(&mut engine, &mut shown, &[]);
        let target = node(&mut engine, "leaving");
        assert!(shown.scene.row::<Dialog>(target).is_some());
        let before = engine.walk().unwrap();
        assert_eq!(press(&mut engine, "leave"), Verdict::CommitRefused);
        assert_eq!(engine.state(&["tick".into()]).unwrap(), ["0"]);
        assert_eq!(engine.walk().unwrap(), before);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn missing_dialog_after_reveal_refuses_without_moving_the_list() {
    let plan = contract::compile(DELIVERY).unwrap().encode();
    for publish in [RECEIPTS, WALK] {
        let mut engine = engine(&plan, publish);
        let mut shown = Presented::new();
        apply_and_ack(&mut engine, &mut shown, &[]);
        let before = engine.walk().unwrap();
        assert_eq!(press(&mut engine, "seek-missing"), Verdict::CommitRefused);
        assert_eq!(
            engine.walk().unwrap(),
            before,
            "I2: refusal changed the document"
        );
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(
            press(&mut engine, "mount"),
            Verdict::Accepted,
            "the refused reveal leaves the engine usable"
        );
    }
}

#[test]
fn close_reaches_the_host_before_its_open_report() {
    let plan = contract::compile(DELIVERY).unwrap().encode();
    for invoker in [false, true] {
        let mut engine = engine(&plan, RECEIPTS);
        let mut shown = Presented::new();
        apply_and_ack(&mut engine, &mut shown, &[]);
        assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
        let target = node(&mut engine, "confirm");
        let opening = engine.take_revision().unwrap().unwrap();
        shown.apply(&opening);
        if invoker {
            assert_eq!(engine.acknowledge(stamp(&opening)), Verdict::Accepted);
            assert_eq!(
                shown
                    .scene
                    .row::<Invocation>(node(&mut engine, "invoker"))
                    .unwrap()
                    .0
                    .target,
                target,
            );
            assert_eq!(
                native_press(&mut engine, &shown, "invoker"),
                Verdict::Accepted
            );
        } else {
            shown.ack(&mut engine, &[show(target)]);
        }
        assert_eq!(press(&mut engine, "hide"), Verdict::Accepted);
        let closing = engine.take_revision().unwrap().unwrap();
        engine.set_presented_dialogs(&[target]);
        shown.apply(&closing);
        shown.ack(&mut engine, &[close(target)]);
        // Even after the acknowledgement, an old opening report cannot re-open the expectation.
        engine.set_presented_dialogs(&[target]);
        assert_eq!(press(&mut engine, "hide"), Verdict::Accepted);
        apply_and_ack(&mut engine, &mut shown, &[]);
        engine.set_presented_dialogs(&[]);
    }
}

#[test]
fn back_does_not_run_an_unacknowledged_guard() {
    let plan = contract::compile(DELIVERY).unwrap().encode();
    for take_before_back in [false, true] {
        let mut engine = engine(&plan, RECEIPTS);
        let mut shown = Presented::new();
        apply_and_ack(&mut engine, &mut shown, &[]);
        assert_eq!(press(&mut engine, "toggle-guard"), Verdict::Accepted);
        assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
        let in_flight = take_before_back.then(|| engine.take_revision().unwrap().unwrap());
        let back = event(&mut engine, Event::Back);
        assert_eq!(
            engine.state(&["guarded".into()]).unwrap(),
            ["0"],
            "I4: Back from the home visit ran the hidden next visit's guard"
        );
        assert!(matches!(back, Verdict::Dropped | Verdict::Accepted));
        if let Some(revision) = in_flight {
            shown.apply(&revision);
            shown.ack(&mut engine, &[]);
        }
    }
}

#[test]
fn plain_back_between_commit_and_apply_keeps_the_router_fallback() {
    let plan = contract::compile(DELIVERY).unwrap().encode();
    for publisher in [RECEIPTS, WALK] {
        for take_before_back in [false, true] {
            let mut engine = engine(&plan, publisher);
            let mut shown = Presented::new();
            apply_and_ack(&mut engine, &mut shown, &[]);
            assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
            let in_flight = take_before_back.then(|| engine.take_revision().unwrap().unwrap());
            assert_eq!(event(&mut engine, Event::Back), Verdict::Accepted);
            assert_eq!(engine.url(), "/");
            if let Some(revision) = in_flight {
                shown.apply(&revision);
                shown.ack(&mut engine, &[]);
            }
            shown.publish(&mut engine, &[]);
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Mount,
    Show,
    Close,
    ShowClose,
    CloseShow,
    ShowAlert,
    CloseAlert,
    RevealShow,
    RefusedTurn,
    Invoker(EventStamp),
    Dismiss(EventStamp),
    ToggleGuard,
    ReplaceGuard,
    Tick,
    Take,
    Apply,
    Ack,
    OldAck,
    PreviousConstructionAck,
    RepeatedAck,
    ProbeStamps,
    Draw,
    Report(u8),
    RefuseFirst,
    RefuseRevision,
    Resend,
    Snapshot,
    Reload,
    Reopen,
    Replay,
    Back,
    Push,
    Pop,
}

impl Op {
    const ALL: [Self; 37] = [
        Self::Mount,
        Self::Show,
        Self::Close,
        Self::ShowClose,
        Self::CloseShow,
        Self::ShowAlert,
        Self::CloseAlert,
        Self::RevealShow,
        Self::RefusedTurn,
        Self::Invoker(EventStamp::Applied),
        Self::Invoker(EventStamp::Older),
        Self::Dismiss(EventStamp::Applied),
        Self::Dismiss(EventStamp::Older),
        Self::ToggleGuard,
        Self::ReplaceGuard,
        Self::Tick,
        Self::Take,
        Self::Apply,
        Self::Ack,
        Self::OldAck,
        Self::PreviousConstructionAck,
        Self::RepeatedAck,
        Self::ProbeStamps,
        Self::Draw,
        Self::Report(0),
        Self::Report(1),
        Self::Report(2),
        Self::Report(3),
        Self::RefuseRevision,
        Self::Resend,
        Self::Snapshot,
        Self::Reload,
        Self::Reopen,
        Self::Replay,
        Self::Back,
        Self::Push,
        Self::Pop,
    ];
}

#[derive(Clone, Copy, Debug)]
enum EventStamp {
    Applied,
    Older,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogId {
    Confirm,
    Alert,
}

impl DialogId {
    fn test_id(self) -> &'static str {
        match self {
            Self::Confirm => "confirm",
            Self::Alert => "alert-dialog",
        }
    }
}

type Intent = (DialogId, DialogAction);

struct Flight {
    revision: Frame,
    applied: bool,
    commands: Vec<Intent>,
    visit: Option<usize>,
    guard: Option<(usize, bool)>,
    confirm: bool,
}

#[derive(Clone, Copy)]
enum Seed {
    None,
    PresentAtCommit,
    RepeatPresentation,
    AcknowledgeRefused,
    StrandBack,
}

struct Sequence<'a> {
    plan: &'a [u8],
    canvas_plan: &'a [u8],
    door: Kind,
    publisher: exact_engine_interim::Publish,
    engine: Door,
    snapshot: Displayed,
    on_platform: Vec<DialogId>,
    expected: Vec<DialogId>,
    reported: Vec<DialogId>,
    requests: Vec<Intent>,
    flight: Option<Flight>,
    last: Option<(Stamp, bool)>,
    older: Option<(Stamp, bool)>,
    previous: Option<Stamp>,
    reports: std::collections::VecDeque<(usize, Vec<u32>)>,
    mounted: bool,
    detail: Option<usize>,
    shown_detail: Option<usize>,
    guard: Option<(usize, bool)>,
    shown_guard: Option<(usize, bool)>,
    dirty: bool,
    alternate: bool,
    next_visit: usize,
    guards: usize,
    operations: usize,
    turns: usize,
    presentations: usize,
    reveal_refusals: usize,
    replays: usize,
    edits: [usize; 9],
    seed: Seed,
}

fn transition(stack: &mut Vec<DialogId>, (id, action): Intent) -> bool {
    match (action, stack.iter().position(|open| *open == id)) {
        (DialogAction::ShowModal, None) => stack.push(id),
        (DialogAction::Close, Some(index)) => {
            stack.remove(index);
        }
        _ => return false,
    }
    true
}

fn release(stack: &mut Vec<DialogId>, intent: Intent, reported: &[DialogId]) -> bool {
    if !transition(stack, intent) {
        return false;
    }
    if intent.1 == DialogAction::Close {
        if let Some(index) = reported.iter().position(|id| *id == intent.0) {
            stack.retain(|id| !reported[index + 1..].contains(id));
        }
    }
    true
}

impl<'a> Sequence<'a> {
    fn new(
        plan: &'a [u8],
        canvas_plan: &'a [u8],
        door: Kind,
        publisher: exact_engine_interim::Publish,
        seed: Seed,
        url: &str,
    ) -> Self {
        let detail = (url == "/next").then_some(1);
        Self {
            plan,
            canvas_plan,
            door,
            publisher,
            engine: door.open(plan, canvas_plan, publisher, url),
            snapshot: door.displayed(),
            on_platform: vec![],
            expected: vec![],
            reported: vec![],
            requests: vec![],
            flight: None,
            last: None,
            older: None,
            previous: None,
            reports: Default::default(),
            mounted: false,
            detail,
            shown_detail: None,
            guard: None,
            shown_guard: None,
            dirty: false,
            alternate: false,
            next_visit: usize::from(detail.is_some()),
            guards: 0,
            operations: 0,
            turns: 0,
            presentations: 0,
            reveal_refusals: 0,
            replays: 0,
            edits: [0; 9],
            seed,
        }
    }

    fn observe(
        &mut self,
        commands: Vec<DialogCommand>,
        expected: &[Intent],
        applied: bool,
    ) -> Result<(), String> {
        if !applied && !commands.is_empty() {
            return Err(format!("I1: commands before application: {commands:?}"));
        }
        let actual: Vec<_> = commands
            .into_iter()
            .map(|command| {
                let target = [DialogId::Confirm, DialogId::Alert]
                    .into_iter()
                    .find(|id| self.engine.find(id.test_id()) == Some(command.target));
                if !self.snapshot.dialog(command.target) {
                    return Err(format!(
                        "I1: command target absent from the displayed revision: {command:?}"
                    ));
                }
                target
                    .map(|id| (id, command.action))
                    .ok_or_else(|| format!("I1: unexpected target: {command:?}"))
            })
            .collect::<Result<_, _>>()?;
        if actual != expected {
            let invariant = if expected.is_empty() { "I2" } else { "I1" };
            return Err(format!(
                "{invariant}: got {actual:?}, expected {expected:?}"
            ));
        }
        for intent in actual {
            if !release(&mut self.on_platform, intent, &self.reported) {
                return Err(format!("I3: idle command was delivered: {intent:?}"));
            }
        }
        Ok(())
    }

    fn take(&mut self) -> Result<(), String> {
        if self.flight.is_some() {
            if self.engine.take()?.is_some() {
                return Err("I1: second revision escaped while one was in flight".into());
            }
            return Ok(());
        }
        let mut requested = self.expected.clone();
        let intents = std::mem::take(&mut self.requests);
        let commands: Vec<_> = intents
            .iter()
            .copied()
            .filter(|intent| release(&mut requested, *intent, &self.reported))
            .collect();
        let Some(revision) = self.engine.take()? else {
            return if commands.is_empty() {
                Ok(())
            } else {
                Err(format!("I1: no revision for {commands:?}"))
            };
        };
        self.edits[8] += usize::from(self.engine.drawing_only());
        if matches!(self.seed, Seed::StrandBack) && self.shown_guard != self.guard {
            return Ok(());
        }
        if matches!(self.seed, Seed::PresentAtCommit) && !commands.is_empty() {
            let early = self.engine.acknowledge(&revision.stamp()).unwrap();
            self.observe(early, &commands, false)?;
        }
        self.flight = Some(Flight {
            revision,
            applied: false,
            commands: intents,
            visit: self.detail,
            guard: self.guard,
            confirm: self.mounted,
        });
        Ok(())
    }

    fn apply(&mut self) -> Result<(), String> {
        if let Some(flight) = &mut self.flight {
            if !flight.applied {
                self.snapshot.apply(&flight.revision)?;
                flight.applied = true;
            }
        }
        Ok(())
    }

    fn ack(&mut self) -> Result<(), String> {
        let Some(flight) = self.flight.take_if(|flight| flight.applied) else {
            return Ok(());
        };
        let stamp = flight.revision.stamp();
        let commands = self
            .engine
            .acknowledge(&stamp)
            .map_err(|error| format!("I1: applied publication refused: {error:?}"))?;
        let wanted: Vec<_> = flight
            .commands
            .into_iter()
            .filter(|intent| release(&mut self.expected, *intent, &self.reported))
            .collect();
        let repeated = matches!(self.seed, Seed::RepeatPresentation).then(|| commands.clone());
        self.observe(commands, &wanted, true)?;
        if let Some(commands) = repeated {
            self.observe(commands, &[], true)?;
        }
        if self
            .last
            .as_ref()
            .is_some_and(|(last, _)| last.revision() != stamp.revision())
        {
            self.older = self.last.take();
        }
        self.last = Some((stamp, flight.confirm));
        self.presentations += 1;
        self.shown_detail = flight.visit;
        self.shown_guard = flight.guard;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), String> {
        self.apply()?;
        self.ack()?;
        self.take()?;
        self.apply()?;
        self.ack()
    }

    fn native(&mut self, stamp: EventStamp, invoker: bool) -> Result<(), String> {
        use DialogAction::{Close, ShowModal};
        use DialogId::Confirm;
        let revision = match stamp {
            EventStamp::Applied => self.snapshot.revision(),
            EventStamp::Older => {
                let Some((older, true)) = &self.older else {
                    return Ok(());
                };
                older.revision()
            }
        };
        let control = if invoker { "invoker" } else { "confirm" };
        let Some(id) = self.engine.find(control) else {
            return Ok(());
        };
        let Some(generation) = self.snapshot.generation(id) else {
            return Ok(());
        };
        if !invoker && !self.on_platform.contains(&Confirm) {
            return Ok(());
        }
        let target = Target::new(revision, id, generation);
        let verdict = self.engine.input(Event::Native {
            target,
            kind: if invoker {
                NativeEvent::Activate
            } else {
                NativeEvent::Close
            },
            request: 0,
            value: String::new(),
        });
        if verdict != Verdict::Accepted {
            return Err(format!(
                "I3: {control} at {stamp:?} was refused: {verdict:?}"
            ));
        }
        match stamp {
            EventStamp::Applied if self.flight.as_ref().is_some_and(|flight| flight.applied) => {
                self.edits[usize::from(!invoker)] += 1;
            }
            EventStamp::Older => self.edits[2 + usize::from(!invoker)] += 1,
            EventStamp::Applied => {}
        }
        let intent = (Confirm, if invoker { ShowModal } else { Close });
        transition(&mut self.on_platform, intent);
        transition(&mut self.expected, intent);
        Ok(())
    }

    fn replay(&self, take_before_reopen: bool) -> Result<(), String> {
        let open = || {
            self.door
                .open(self.plan, self.canvas_plan, self.publisher, "/")
        };
        let mut old = open();
        let initial = old.take()?.ok_or("I2: no initial publication for replay")?;
        if old.silent(&initial.stamp()) != Verdict::Accepted
            || old.press("mount") != Verdict::Accepted
        {
            return Err("I2: journal could not run its mount turn".into());
        }
        let mounted = old
            .take()?
            .ok_or("I2: no mounted publication before replay")?;
        if old.silent(&mounted.stamp()) != Verdict::Accepted
            || old.press("show") != Verdict::Accepted
        {
            return Err("I2: journal could not run its pending show".into());
        }
        if take_before_reopen {
            old.take()?
                .ok_or("I2: no pending publication before replay")?;
        }
        let mut reopened = open();
        let mut displayed = self.door.displayed();
        let whole = reopened
            .take()?
            .ok_or("I2: replay's initial publication is missing")?;
        displayed.apply(&whole)?;
        if reopened.silent(&whole.stamp()) != Verdict::Accepted
            || reopened.press("mount") != Verdict::Accepted
        {
            return Err("I2: replay could not reconstruct the mounted turn".into());
        }
        let restored = reopened
            .take()?
            .ok_or("I2: replay's mounted publication is missing")?;
        displayed.apply(&restored)?;
        if reopened.silent(&restored.stamp()) != Verdict::Accepted
            || reopened.press("show") != Verdict::Accepted
        {
            return Err("I2: replay could not reconstruct the pending show".into());
        }
        let retired = if take_before_reopen {
            reopened
                .take()?
                .ok_or("I2: replay's pending publication is missing")?
                .stamp()
        } else {
            restored.stamp()
        };
        if !reopened.finish_replay() {
            return Err("I2: replay did not retire historical commands".into());
        }
        let frame = reopened
            .take()?
            .ok_or("I2: replay needs a new whole publication")?;
        if !frame.whole()
            || reopened.acknowledge(&retired).is_ok()
            || reopened.acknowledge(&mounted.stamp()) != Err(Verdict::StaleGeneration)
        {
            return Err("I2: replay accepted an earlier publication".into());
        }
        let mut displayed = self.door.displayed();
        displayed.apply(&frame)?;
        if reopened.acknowledge(&frame.stamp()) != Ok(vec![]) || reopened.take()?.is_some() {
            return Err("I2: replay left a historical command to publish".into());
        }
        Ok(())
    }

    fn report(&mut self, stack: &[u32]) {
        self.reported = stack
            .iter()
            .filter_map(|node| {
                [DialogId::Confirm, DialogId::Alert]
                    .into_iter()
                    .find(|id| self.engine.find(id.test_id()) == Some(*node))
            })
            .collect();
        self.engine.report(stack);
    }

    fn operate(&mut self, op: Op) -> Result<(), String> {
        use DialogAction::{Close, ShowModal};
        use DialogId::{Alert, Confirm};
        self.operations += 1;
        while self
            .reports
            .front()
            .is_some_and(|(when, _)| *when <= self.operations)
        {
            let (_, stack) = self.reports.pop_front().unwrap();
            self.report(&stack);
        }
        let action: Option<(&str, &[Intent])> = match op {
            Op::Mount if !self.mounted => Some(("mount", &[(Confirm, ShowModal)])),
            Op::Show if self.mounted => Some(("show", &[(Confirm, ShowModal)])),
            Op::Close if self.mounted => Some(("hide", &[(Confirm, Close)])),
            Op::ShowClose if self.mounted => {
                Some(("show-close", &[(Confirm, ShowModal), (Confirm, Close)]))
            }
            Op::CloseShow if self.mounted => {
                Some(("close-show", &[(Confirm, Close), (Confirm, ShowModal)]))
            }
            Op::Tick => Some(("tick", &[])),
            Op::ShowAlert => Some(("alert", &[(Alert, ShowModal)])),
            Op::CloseAlert => Some(("close-alert", &[(Alert, Close)])),
            // List-reveal dialog validation awaits atomic document phases.
            Op::RevealShow => {
                let before = self.engine.core().walk()?;
                let verdict = self.engine.press("seek");
                if verdict != Verdict::CommitRefused || self.engine.core().walk()? != before {
                    return Err(format!(
                        "I1: remove the awaited reveal refusal; saw {verdict:?}"
                    ));
                }
                self.reveal_refusals += 1;
                None
            }
            _ => None,
        };
        if let Some((control, intents)) = action {
            let verdict = self.engine.press(control);
            if verdict != Verdict::Accepted {
                return Err(format!("I1: {control} was refused: {verdict:?}"));
            }
            self.turns += 1;
            self.mounted |= matches!(op, Op::Mount);
            self.requests.extend_from_slice(intents);
            if matches!(self.seed, Seed::PresentAtCommit) {
                self.take()?;
            }
        }
        match op {
            Op::RefusedTurn => {
                let before = self.engine.core().walk()?;
                if self.engine.press("refused") != Verdict::CommitRefused
                    || self.engine.core().walk()? != before
                {
                    return Err("I2: refused turn changed the document".into());
                }
            }
            Op::Invoker(stamp) => self.native(stamp, true)?,
            Op::Dismiss(stamp) => self.native(stamp, false)?,
            Op::ToggleGuard => {
                if self.engine.press("toggle-guard") != Verdict::Accepted {
                    return Err("I4: toggling the guard was refused".into());
                }
                self.dirty = !self.dirty;
                if self.detail.is_some() {
                    self.guard = self.dirty.then_some((self.operations, self.alternate));
                    self.edits[if self.dirty { 4 } else { 5 }] += 1;
                }
            }
            Op::ReplaceGuard if let Some((mounted, _)) = self.guard => {
                if self.engine.press("replace-guard") != Verdict::Accepted {
                    return Err("I4: replacing the guard was refused".into());
                }
                self.alternate = !self.alternate;
                self.guard = Some((mounted, self.alternate));
            }
            Op::Take => self.take()?,
            Op::Apply => self.apply()?,
            Op::Ack => self.ack()?,
            Op::OldAck | Op::PreviousConstructionAck | Op::RepeatedAck => {
                let past = match op {
                    Op::OldAck => self.older.as_ref().map(|(stamp, _)| stamp),
                    Op::PreviousConstructionAck => self.previous.as_ref(),
                    _ => self.last.as_ref().map(|(stamp, _)| stamp),
                };
                if let Some(stamp) = past {
                    let commands = self.engine.acknowledge(stamp).unwrap_or_default();
                    self.observe(commands, &[], !matches!(op, Op::PreviousConstructionAck))?;
                }
            }
            Op::Draw => self.engine.draw()?,
            Op::ProbeStamps => {
                let current = self.flight.as_ref().map(|flight| flight.revision.stamp());
                for stamp in current
                    .as_ref()
                    .into_iter()
                    .chain(self.last.as_ref().map(|(stamp, _)| stamp))
                    .chain(self.older.as_ref().map(|(stamp, _)| stamp))
                    .chain(self.previous.as_ref())
                {
                    self.engine.probe_foreign_release(stamp)?;
                    self.edits[7] += 1;
                }
            }
            Op::Report(delay) => {
                let stack = self
                    .on_platform
                    .iter()
                    .map(|id| self.engine.find(id.test_id()).unwrap())
                    .collect::<Vec<_>>();
                if delay == 0 && self.reports.is_empty() {
                    self.report(&stack);
                } else {
                    let when = self.operations + usize::from(delay);
                    let when = self
                        .reports
                        .back()
                        .map_or(when, |(last, _)| when.max(*last));
                    self.reports.push_back((when, stack));
                }
            }
            Op::RefuseFirst | Op::RefuseRevision => {
                if matches!(op, Op::RefuseFirst) {
                    self.take()?;
                }
                if let Some(flight) = self.flight.take_if(|flight| !flight.applied) {
                    self.previous = Some(flight.revision.stamp());
                    if matches!(self.seed, Seed::AcknowledgeRefused) {
                        let commands = self.engine.acknowledge(&flight.revision.stamp()).unwrap();
                        if !commands.is_empty() {
                            return Err(format!("I2: refused revision delivered {commands:?}"));
                        }
                    }
                    let refused = flight.revision.stamp();
                    if self.engine.refuse(&refused) != Verdict::Accepted {
                        return Err("I2: unapplied publication could not be refused".into());
                    }
                    self.engine.probe_foreign_release(&refused)?;
                    self.edits[7] += 1;
                }
            }
            Op::Resend => self.flush()?,
            Op::Snapshot => {
                let before = self.engine.core().walk()?;
                if self.engine.core().walk()? != before {
                    return Err("I2: snapshot changed the document".into());
                }
            }
            Op::Reload | Op::Reopen => {
                let previous = self
                    .flight
                    .as_ref()
                    .map(|flight| flight.revision.stamp())
                    .or_else(|| self.last.as_ref().map(|(stamp, _)| stamp.clone()))
                    .or_else(|| self.previous.clone());
                let reports = std::mem::take(&mut self.reports);
                let counts = (
                    self.operations,
                    self.turns,
                    self.presentations,
                    self.reveal_refusals,
                    self.replays,
                    self.edits,
                );
                let url = if matches!(op, Op::Reload) {
                    self.engine.core().url()
                } else {
                    "/".into()
                };
                *self = Self::new(
                    self.plan,
                    self.canvas_plan,
                    self.door,
                    self.publisher,
                    self.seed,
                    &url,
                );
                (
                    self.operations,
                    self.turns,
                    self.presentations,
                    self.reveal_refusals,
                    self.replays,
                    self.edits,
                ) = counts;
                self.previous = previous;
                self.reports = reports;
                self.flush()?;
            }
            Op::Replay => {
                let take_before_reopen = self.operations % 2 == 0;
                if matches!(self.door, Kind::Ordinary) {
                    super::journal::replay(take_before_reopen)?;
                } else {
                    self.replay(take_before_reopen)?;
                }
                self.replays += 1;
            }
            Op::Back => {
                let verdict = self.engine.input(Event::Back);
                let expected = if self.detail.is_some()
                    && self.shown_detail == self.detail
                    && self.shown_guard.is_some()
                    && self.shown_guard == self.guard
                {
                    self.guards += 1;
                    Verdict::Accepted
                } else if self.shown_guard.is_some() || self.guard.is_some() {
                    Verdict::Dropped
                } else {
                    self.detail = None;
                    Verdict::Accepted
                };
                let url = if self.detail.is_some() { "/next" } else { "/" };
                if verdict != expected || self.engine.core().url() != url {
                    return Err(format!(
                        "I4: Back returned {verdict:?} at {}, wanted {expected:?} at {url}",
                        self.engine.core().url()
                    ));
                }
                if verdict == Verdict::Dropped {
                    if self.flight.is_none() {
                        self.take()?;
                    }
                    if self.flight.is_none() {
                        return Err("I5: Back dropped with no revision to acknowledge".into());
                    }
                    self.edits[6] += 1;
                }
                if self.engine.core().state(&["guarded".into()]).unwrap()
                    != [self.guards.to_string()]
                {
                    return Err(
                        "I4: Back dispatched to a visit the host had not acknowledged".into(),
                    );
                }
            }
            Op::Push if self.detail.is_none() => {
                if self.engine.press("push") != Verdict::Accepted {
                    return Err("I4: push refused".into());
                }
                self.next_visit += 1;
                self.detail = Some(self.next_visit);
                self.guard = self.dirty.then_some((self.operations, self.alternate));
            }
            Op::Pop if self.detail.is_some() => {
                if self.engine.press("pop") != Verdict::Accepted {
                    return Err("I4: pop refused".into());
                }
                self.detail = None;
                self.guard = None;
            }
            _ => {}
        }
        if self.on_platform != self.expected {
            return Err(format!(
                "I3: host stack {:?}, wanted {:?}",
                self.on_platform, self.expected
            ));
        }
        Ok(())
    }
}

fn run_door(
    plan: &[u8],
    canvas_plan: &[u8],
    door: Kind,
    publisher: exact_engine_interim::Publish,
    seed: u64,
    operations: Vec<Op>,
    mutation: Seed,
) -> Result<[usize; 14], String> {
    let mut sequence = Sequence::new(plan, canvas_plan, door, publisher, mutation, "/");
    if !matches!(operations.first(), Some(Op::RefuseFirst)) {
        sequence.flush()?;
    }
    for (index, &op) in operations.iter().enumerate() {
        sequence.operate(op).map_err(|error| {
            format!(
                "seed {seed}, operation {}: {error}\noperations: {:?}",
                index + 1,
                &operations[..=index]
            )
        })?;
    }
    sequence
        .flush()
        .map_err(|error| format!("seed {seed}, settling: {error}\noperations: {operations:?}"))?;
    Ok([
        sequence.operations,
        sequence.turns,
        sequence.presentations,
        sequence.reveal_refusals,
        sequence.replays,
        sequence.edits[0],
        sequence.edits[1],
        sequence.edits[2],
        sequence.edits[3],
        sequence.edits[4],
        sequence.edits[5],
        sequence.edits[6],
        sequence.edits[7],
        sequence.edits[8],
    ])
}

fn run_sequence(
    plan: &[u8],
    publisher: exact_engine_interim::Publish,
    seed: u64,
    operations: Vec<Op>,
    mutation: Seed,
) -> Result<[usize; 14], String> {
    run_door(
        plan,
        &[],
        Kind::Ordinary,
        publisher,
        seed,
        operations,
        mutation,
    )
}

fn generated(seed: u64) -> Vec<Op> {
    use EventStamp::{Applied, Older};
    use Op::*;
    let mut operations = match seed / 2 {
        0 => vec![
            Mount,
            Resend,
            Tick,
            Take,
            Apply,
            Dismiss(Applied),
            Ack,
            Show,
            Resend,
        ],
        1 => vec![
            Mount,
            Resend,
            Close,
            Resend,
            Tick,
            Take,
            Apply,
            Invoker(Applied),
            Ack,
            Close,
            Resend,
        ],
        2 => vec![Mount, Resend, Tick, Resend, Dismiss(Older), Close, Resend],
        3 => vec![Mount, Resend, Close, Resend, Invoker(Older), Close, Resend],
        4 => vec![
            Push,
            Resend,
            ToggleGuard,
            Back,
            Resend,
            ToggleGuard,
            Back,
            Resend,
        ],
        5 => vec![
            Push,
            Resend,
            ToggleGuard,
            Resend,
            ReplaceGuard,
            Back,
            Resend,
            Back,
        ],
        6 => vec![
            Draw,
            Resend,
            Mount,
            Take,
            ProbeStamps,
            Apply,
            Ack,
            ProbeStamps,
        ],
        7 => vec![RefuseFirst, ShowAlert, Resend, ProbeStamps],
        _ => vec![],
    };
    operations.extend([RevealShow, Replay]);
    let mut random = seed;
    operations.resize_with(48, || {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        Op::ALL[((random >> 32) as usize) % Op::ALL.len()]
    });
    operations
}

#[test]
fn generated_delivery_sequences_match_the_model_host() {
    let plan = contract::compile(DELIVERY).unwrap().encode();
    #[cfg(exact_canvas_draw)]
    let canvas_plan = contract::compile(&format!(
        "{DELIVERY}      canvas surface=rectangle() width=20 height=10\n"
    ))
    .unwrap()
    .encode();
    #[cfg(not(exact_canvas_draw))]
    let canvas_plan = [];
    let mut failures = Vec::new();
    for &door in doors::ALL {
        if std::panic::catch_unwind(|| compare_generated(&plan, &canvas_plan, door)).is_err() {
            failures.push(door);
        }
    }
    assert!(failures.is_empty(), "failed doors: {failures:?}");
}

fn compare_generated(plan: &[u8], canvas_plan: &[u8], door: Kind) {
    let started = std::time::Instant::now();
    let sequences = if cfg!(debug_assertions) { 32 } else { 256 };
    let mut by_publisher = [[0; 14]; 2];
    for seed in 0..sequences {
        let publish = if seed % 2 == 0 { RECEIPTS } else { WALK };
        let measured = run_door(
            plan,
            canvas_plan,
            door,
            publish,
            seed as u64,
            generated(seed as u64),
            Seed::None,
        )
        .unwrap();
        for (total, count) in by_publisher[seed % 2].iter_mut().zip(measured) {
            *total += count;
        }
    }
    for counts in by_publisher {
        assert!(counts[5..13].iter().all(|count| *count > 0), "{counts:?}");
        #[cfg(exact_canvas_draw)]
        if matches!(door, Kind::Canvas) {
            assert!(counts[13] > 0, "no drawing-only publication: {counts:?}");
        }
    }
    let counts: [usize; 14] =
        std::array::from_fn(|index| by_publisher[0][index] + by_publisher[1][index]);
    let [operations, turns, publications, reveal_refusals, replays, applied_activations, applied_dismissals, older_activations, older_dismissals, guard_mounts, guard_unmounts, guarded_drops, foreign_probes, drawing_only] =
        counts;
    assert_eq!(operations, sequences * 48);
    assert!(
        turns >= 3 * sequences
            && publications >= 2 * sequences
            && reveal_refusals >= sequences
            && replays >= sequences,
        "{counts:?}"
    );
    println!(
        "applied activations {applied_activations}, applied dismissals {applied_dismissals}, older activations {older_activations}, older dismissals {older_dismissals}, guard mounts {guard_mounts}, guard unmounts {guard_unmounts}, I5 guarded drops with a pending revision {guarded_drops}"
    );
    println!(
        "{door:?}: {sequences} sequences, {operations} operations, {turns} accepted action turns, {publications} acknowledged publications, {foreign_probes} foreign stamp probes, {drawing_only} drawing-only publications, {reveal_refusals} awaited reveal refusals and {replays} session journal replays in {:?}",
        started.elapsed()
    );
}

#[test]
fn the_same_model_catches_early_repeated_and_refused_delivery() {
    use Op::*;
    let plan = contract::compile(DELIVERY).unwrap().encode();
    for (seed, mutation, ops, reason) in [
        (
            1,
            Seed::PresentAtCommit,
            vec![Mount],
            "I1: commands before application",
        ),
        (
            2,
            Seed::RepeatPresentation,
            vec![Mount, Take, Apply, Ack],
            "I2: got",
        ),
        (
            3,
            Seed::AcknowledgeRefused,
            vec![Mount, Take, RefuseRevision],
            "I2: refused revision delivered",
        ),
        (
            4,
            Seed::StrandBack,
            vec![Push, Resend, ToggleGuard, Back],
            "I5: Back dropped with no revision to acknowledge",
        ),
    ] {
        let error = run_sequence(&plan, RECEIPTS, seed, ops, mutation).unwrap_err();
        assert!(error.contains(reason), "{error}");
        println!("{error}");
    }
}

#[test]
fn short_sequences_cover_reopen_late_reports_and_unshown_back() {
    use Op::*;
    let plan = contract::compile(DELIVERY).unwrap().encode();
    for (seed, ops) in [
        (
            1,
            vec![
                Mount,
                Take,
                Reopen,
                Mount,
                Take,
                PreviousConstructionAck,
                Apply,
                Ack,
            ],
        ),
        (
            3,
            vec![Mount, Take, Apply, Ack, Report(3), Close, Take, Apply, Ack],
        ),
        (
            4,
            vec![
                Push,
                Take,
                Apply,
                Back,
                Ack,
                Push,
                ToggleGuard,
                Back,
                Resend,
                Back,
                ToggleGuard,
                Back,
                Resend,
                Back,
            ],
        ),
        (
            5,
            vec![
                Mount,
                Take,
                Apply,
                Ack,
                ShowAlert,
                Take,
                Apply,
                Ack,
                Report(3),
                ShowAlert,
                Close,
                Take,
                Apply,
                Ack,
                CloseAlert,
                Take,
                Apply,
                Ack,
            ],
        ),
        (
            31,
            vec![
                Mount,
                Take,
                Apply,
                Ack,
                Close,
                Take,
                Apply,
                Ack,
                Show,
                Take,
                Invoker(EventStamp::Applied),
                Apply,
                Ack,
            ],
        ),
        (
            32,
            vec![
                Mount,
                Take,
                RefuseRevision,
                Resend,
                OldAck,
                ShowClose,
                Take,
                Apply,
                Ack,
            ],
        ),
        (
            33,
            vec![
                Mount, Take, Apply, Ack, Close, Show, Take, OldAck, Apply, Ack,
            ],
        ),
    ] {
        run_sequence(&plan, RECEIPTS, seed, ops, Seed::None).unwrap();
    }
}

#[test]
#[cfg(debug_assertions)]
fn unselected_dialog_carrier_does_no_commit_work() {
    for publisher in [RECEIPTS, WALK] {
        for retained in [8, 64] {
            let rows = "      text \"Retained\"\n".repeat(retained);
            let plan = contract::compile(&format!(
                "component App\n  state count = 0\n  action advance\n    count = count + 1\n  view\n    main\n      button press=advance testId=\"advance\"\n        text `${{count}}`\n{rows}"
            ))
            .unwrap()
            .encode();
            let new = || {
                Interim::from_plan(
                    &plan,
                    SESSION,
                    Box::new(Fixed),
                    DEFAULT_VIEWPORT,
                    Linked(Links::ALL, publisher),
                )
                .unwrap()
            };
            let (mut control, mut checked) = (new(), new());
            assert!(!checked.select_dialog_commands().unwrap());
            for engine in [&mut control, &mut checked] {
                engine.open("/").unwrap();
            }
            let (mut control_scene, mut checked_scene) = (Presented::new(), Presented::new());
            control_scene.publish(&mut control, &[]);
            checked_scene.publish(&mut checked, &[]);
            checked.take_dialog_calls();
            let started = std::time::Instant::now();
            assert_eq!(
                native_press(&mut checked, &checked_scene, "advance"),
                Verdict::Accepted
            );
            checked_scene.publish(&mut checked, &[]);
            let counts = checked.take_dialog_work();
            let calls = checked.take_dialog_calls();
            assert_eq!(calls, [0; 3], "dialog calls on a counter-only turn");
            assert_eq!(counts, [0; 5]);
            assert_eq!(checked.take_dialog_delivery_work(), [0; 6]);
            println!(
                "{retained} retained rows, unselected dialog calls {calls:?}, work {counts:?}, {:?}",
                started.elapsed()
            );

            assert_eq!(
                native_press(&mut control, &control_scene, "advance"),
                Verdict::Accepted
            );
            control_scene.publish(&mut control, &[]);
            assert_eq!(checked_scene.scene.header, control_scene.scene.header);
            assert_eq!(checked_scene.scene.tables(), control_scene.scene.tables());
            assert!(checked.take_revision().unwrap().is_none());
        }
    }
}
