use super::*;
use exact_scene::{Snapshot, Target};
use std::cell::Cell;

const SECRET: &str = "private-sequence-payload";
const WIDTH: usize = 48;
const SEEDS: u64 = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Post,
    Forward,
    Equal,
    Backward,
    Nonfinite,
    Shown,
    StaleShown,
    ForeignShown,
    PlainEdit,
    SecureEdit,
    Len,
    Empty,
    Field,
    LegacyLen,
    LegacyPop,
    LegacyDrain,
    LegacyTake,
    LegacyReturn,
    LegacyTemporary,
    Take,
    Restore,
    Run,
    Arm,
    Wake,
    Reset,
    Checkpoint,
    Reopen,
}

impl Op {
    fn generated(seed: u64) -> Vec<Self> {
        use Op::*;
        let choices = [
            Post,
            Forward,
            Equal,
            Backward,
            Nonfinite,
            Shown,
            StaleShown,
            ForeignShown,
            PlainEdit,
            SecureEdit,
            Len,
            Empty,
            Field,
            LegacyLen,
            LegacyPop,
            LegacyDrain,
            LegacyTake,
            LegacyReturn,
            LegacyTemporary,
            Take,
            Restore,
            Run,
            Run,
            Run,
            Arm,
            Wake,
            Reset,
        ];
        let mut random = seed;
        (0..WIDTH)
            .map(|_| {
                random ^= random << 13;
                random ^= random >> 7;
                random ^= random << 17;
                choices[random as usize % choices.len()]
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
enum ResultOf {
    Verdict(Verdict),
    Len(usize),
    Yes(bool),
    Deadline(Option<f64>),
    Done,
}

type ArmDeadline<S> = fn(&mut Interim<S>) -> Option<ArmedDeadline>;
type WakeDeadline<S> = fn(&mut Interim<S>, ArmedDeadline, f64) -> Verdict;

struct Endpoints<S: Answering> {
    capture: Option<fn(&mut Interim<S>) -> ShownIdentity>,
    arm: Option<ArmDeadline<S>>,
    wake: Option<WakeDeadline<S>>,
}

impl<S: Answering> Default for Endpoints<S> {
    fn default() -> Self {
        Self {
            capture: None,
            arm: None,
            wake: None,
        }
    }
}

#[derive(Clone)]
struct Admission {
    event: Event,
    arrival: Option<f64>,
    shown: Option<ShownIdentity>,
    secure: bool,
    wake: bool,
}

type HeldTransfer<S> = (PostedTransfer<Stamp<S>, Shown<S>>, VecDeque<Admission>);

struct Case<S: Answering> {
    engine: Interim<S>,
    app: std::rc::Rc<Compiled>,
    ports: Endpoints<S>,
    targets: [Target; 3],
    identity: Option<ShownIdentity>,
    foreign: Option<ShownIdentity>,
    field_policy: fn(&mut Interim<S>),
    native: bool,
    expected: VecDeque<Admission>,
    held: Option<HeldTransfer<S>>,
    legacy: Option<VecDeque<Event>>,
    // The legacy deque changed length and the next typed operation must restamp it.
    legacy_stamps: Option<Vec<Option<f64>>>,
    arm: Option<ArmedDeadline>,
    at: f64,
}

impl<S: Answering> Case<S>
where
    Interim<S>: Engine,
{
    fn boot(
        app: std::rc::Rc<Compiled>,
        ports: Endpoints<S>,
        field_policy: fn(&mut Interim<S>),
        native: bool,
        capture_now: bool,
    ) -> Self {
        let mut engine = Interim::compiled_with_source(&app, 1).unwrap();
        field_policy(&mut engine);
        engine.open("/").unwrap();
        let targets = Self::present(&mut engine);
        let foreign = ports.capture.map(|capture| {
            let mut other = Interim::compiled_with_source(&app, 2).unwrap();
            capture(&mut other)
        });
        let identity = if capture_now {
            ports.capture.map(|capture| capture(&mut engine))
        } else {
            None
        };
        Self {
            engine,
            app,
            ports,
            targets,
            identity,
            foreign,
            field_policy,
            native,
            expected: VecDeque::new(),
            held: None,
            legacy: None,
            legacy_stamps: None,
            arm: None,
            at: 0.,
        }
    }

    fn present(engine: &mut Interim<S>) -> [Target; 3] {
        let revision = engine.take_revision().unwrap().unwrap();
        let h = revision.header;
        let mut shown = Snapshot::default();
        shown.apply(&revision).unwrap();
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
            Verdict::Accepted
        );
        ["press", "plain", "secure"].map(|test_id| {
            let Answered::Node(Some(node)) = engine
                .sync(Question::Find {
                    test_id: test_id.into(),
                })
                .unwrap()
            else {
                panic!("missing generated input target {test_id}");
            };
            Target::new(h.revision, node, shown.item(node).unwrap().node.generation)
        })
    }

    fn ports(&self) -> Endpoints<S> {
        Endpoints {
            capture: self.ports.capture,
            arm: self.ports.arm,
            wake: self.ports.wake,
        }
    }

    fn stamps(&self) -> Option<&VecDeque<posted::InputStamp<Stamp<S>, Shown<S>>>> {
        self.engine
            .replies
            .as_ref()
            .map(|book| &book.posted_stamps.entries)
    }

    fn fields(
        stamp: &posted::InputStamp<Stamp<S>, Shown<S>>,
    ) -> (Option<f64>, Option<ShownIdentity>, bool) {
        let arrival = Stamp::<S>::export(stamp.arrival.record()).map(Arrival::ms);
        #[cfg(exact_native)]
        let secure = stamp.scope.secure();
        #[cfg(not(exact_native))]
        let secure = false;
        (arrival, stamp.shown.identity(), secure)
    }

    fn restamped(&mut self) {
        if self.legacy_stamps.is_some() {
            let arrival = self
                .stamps()
                .and_then(|stamps| stamps.front())
                .and_then(|stamp| Self::fields(stamp).0);
            for entry in &mut self.expected {
                entry.arrival = arrival;
            }
            self.legacy_stamps = None;
        }
    }

    fn replace_legacy(&mut self, mutate: impl FnOnce(&mut VecDeque<Event>)) -> bool {
        let blocked = self
            .expected
            .iter()
            .any(|entry| entry.shown.is_some() || entry.secure || entry.wake);
        let access = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            mutate(&mut self.engine.posted())
        }));
        assert_eq!(access.is_err(), blocked, "I1: legacy borrow guard");
        if blocked {
            return false;
        }
        let count = self.engine.at.queue.len();
        if count != self.expected.len() {
            let old = self
                .legacy_stamps
                .take()
                .unwrap_or_else(|| self.expected.iter().map(|entry| entry.arrival).collect());
            let mut arrival = old.iter().copied();
            let unchanged_stamps = old.len() == count;
            self.expected = self
                .engine
                .at
                .queue
                .iter()
                .map(|event| Admission {
                    event: event.clone(),
                    arrival: if unchanged_stamps {
                        arrival.next().flatten()
                    } else {
                        None
                    },
                    shown: None,
                    secure: false,
                    wake: false,
                })
                .collect();
            if self.engine.uses_posted_stamps() && !unchanged_stamps {
                self.legacy_stamps = Some(old);
            }
        }
        true
    }

    fn admits(
        &mut self,
        event: Event,
        shown: Option<ShownIdentity>,
        requested: Option<f64>,
        secure: bool,
        wake: bool,
    ) {
        self.restamped();
        let actual = self
            .stamps()
            .and_then(|stamps| stamps.back())
            .map(Self::fields)
            .unwrap_or_default();
        if S::Clock::SELECTED {
            assert!(actual.0.is_some(), "I3: timed admission lacks its arrival");
            if let Some(requested) = requested {
                assert_eq!(actual.0, Some(requested), "I3: supplied admission time");
            }
        }
        assert_eq!(
            (actual.1, actual.2),
            (shown, secure),
            "I3: admission identity or privacy"
        );
        self.expected.push_back(Admission {
            event,
            arrival: actual.0,
            shown,
            secure,
            wake,
        });
    }

    fn check(&self, turns: &[Turn]) {
        assert_eq!(
            self.engine.at.queue.len(),
            self.expected.len(),
            "I1: queue length"
        );
        if self.legacy_stamps.is_none() {
            let n = self.expected.len() * usize::from(self.engine.uses_posted_stamps());
            assert_eq!(
                self.stamps().map_or(0, VecDeque::len),
                n,
                "I1: event and stamp lengths"
            );
            if let Some(stamps) = self.stamps() {
                for (actual, expected) in stamps.iter().zip(&self.expected) {
                    assert_eq!(
                        Self::fields(actual),
                        (expected.arrival, expected.shown, expected.secure),
                        "I3: queued stamp changed"
                    );
                }
            }
        }
        assert!(
            self.engine
                .at
                .queue
                .iter()
                .zip(&self.expected).all(|(actual, expected)| {
                    if expected.wake {
                        matches!((actual, &expected.event),
                            (Event::Clock { by_ms: Some(actual) }, Event::Clock { by_ms: Some(expected) })
                                if actual.to_bits() == expected.to_bits())
                    } else {
                        *actual == expected.event
                    }
                }),
            "I1: FIFO order changed"
        );
        if let Some((carrier, expected)) = &self.held {
            assert_eq!(carrier.len(), expected.len(), "I1: carried length");
            assert!(
                carrier
                    .events
                    .iter()
                    .eq(expected.iter().map(|entry| &entry.event)),
                "I1: carried event order"
            );
            let stamps = &carrier.stamps.entries;
            assert_eq!(
                stamps.len(),
                expected.len() * usize::from(self.engine.uses_posted_stamps()),
                "I1: carried stamp length"
            );
            assert!(
                stamps.iter().zip(expected).all(|(actual, expected)| {
                    Self::fields(actual) == (expected.arrival, expected.shown, expected.secure)
                }),
                "I3: carried stamp changed"
            );
        }
        assert!(
            turns.iter().all(|turn| {
                self.engine
                    .detail(turn.index)
                    .is_none_or(|detail| !format!("{detail:?}").contains(SECRET))
            }),
            "I2: secure edit leaked in a diagnostic record"
        );
        assert!(
            !serde_json::to_string(turns).unwrap().contains(SECRET),
            "I2: secure edit leaked in a turn"
        );
    }

    fn apply(&mut self, op: Op) -> ResultOf {
        use Op::*;
        let press = Event::Press {
            node: self.targets[0].node,
        };
        let mut result = ResultOf::Done;
        match op {
            Post | Forward | Equal | Backward | Nonfinite | Shown | StaleShown | ForeignShown
            | PlainEdit | SecureEdit => {
                let secure = op == SecureEdit && self.native;
                if op == SecureEdit && !secure {
                    return result;
                }
                let stamp = match op {
                    Forward => {
                        self.at += 1.;
                        Some(self.at)
                    }
                    Equal => Some(self.at),
                    Backward => Some(self.at - 1.),
                    Nonfinite => Some(f64::INFINITY),
                    StaleShown if S::Clock::SELECTED => {
                        self.at += 10.;
                        Some(self.at)
                    }
                    _ => None,
                };
                let result_of_post = if matches!(op, Shown | StaleShown | ForeignShown) {
                    let Some(identity) = (if op == ForeignShown {
                        self.foreign
                    } else {
                        self.identity
                    }) else {
                        return result;
                    };
                    let target = self.targets[0];
                    let generation = target.generation + u32::from(op == StaleShown);
                    let verdict = self.engine.queue_shown(
                        identity,
                        target.revision,
                        generation,
                        press.clone().into(),
                        stamp,
                    );
                    if verdict == Verdict::Queued {
                        self.admits(
                            Event::Shown {
                                revision: target.revision,
                                generation,
                                input: Box::new(press),
                            },
                            Some(identity),
                            stamp,
                            false,
                            false,
                        );
                    }
                    if op == ForeignShown {
                        assert_eq!(
                            verdict,
                            Verdict::WrongSession,
                            "I3: wrong-session identity accepted"
                        );
                    }
                    verdict
                } else {
                    let event = match op {
                        PlainEdit => Event::Text {
                            node: self.targets[1].node,
                            text: "draft".into(),
                        },
                        SecureEdit => Event::Text {
                            node: self.targets[2].node,
                            text: SECRET.into(),
                        },
                        _ => press,
                    };
                    let verdict = match stamp {
                        Some(stamp) => self.engine.post_at(event.clone(), stamp),
                        None => self.engine.post(event.clone()),
                    };
                    if verdict == Verdict::Queued {
                        self.admits(event, None, stamp, secure, false);
                    }
                    verdict
                };
                result = ResultOf::Verdict(result_of_post);
            }
            Len => result = ResultOf::Len(self.engine.posted_len()),
            Empty => result = ResultOf::Yes(self.engine.posted_is_empty()),
            Field => {
                let mut target = self.targets[1];
                if (self.at as u64).is_multiple_of(2) {
                    target.generation += 1;
                }
                result = ResultOf::Yes(self.engine.posted_field_edit(target));
            }
            LegacyLen => {
                let mut count = None;
                self.replace_legacy(|q| count = Some(q.len()));
                if let Some(count) = count {
                    result = ResultOf::Len(count)
                }
            }
            LegacyPop => {
                result = ResultOf::Yes(self.replace_legacy(|q| {
                    q.pop_back();
                }));
            }
            LegacyDrain => {
                result = ResultOf::Yes(self.replace_legacy(|q| {
                    q.clear();
                }));
            }
            LegacyTake if self.legacy.is_none() => {
                let mut legacy = None;
                self.replace_legacy(|q| legacy = Some(std::mem::take(q)));
                self.legacy = legacy;
            }
            LegacyReturn => {
                if let Some(mut legacy) = self.legacy.take() {
                    if !self.replace_legacy(|q| {
                        legacy.append(q);
                        std::mem::swap(q, &mut legacy);
                    }) {
                        self.legacy = Some(legacy);
                    }
                }
            }
            LegacyTemporary => {
                self.replace_legacy(|q| {
                    let len = q.len();
                    q.push_back(press);
                    q.truncate(len);
                });
            }
            Take if self.held.is_none() => {
                let target = self.targets[1];
                let stale = Target::new(target.revision, target.node, target.generation + 1);
                let reads = [target, stale].map(|target| self.engine.posted_field_edit(target));
                match self.engine.take_posted() {
                    Ok(carrier) => {
                        assert_eq!(
                            [target, stale].map(|target| carrier.posted_field_edit(target)),
                            reads,
                            "I3: carried field predicate"
                        );
                        if self.legacy_stamps.is_some() {
                            let arrival = carrier
                                .stamps
                                .entries
                                .front()
                                .and_then(|stamp| Self::fields(stamp).0);
                            for entry in &mut self.expected {
                                entry.arrival = arrival;
                            }
                        }
                        self.legacy_stamps = None;
                        self.held = Some((carrier, std::mem::take(&mut self.expected)));
                        result = ResultOf::Verdict(Verdict::Accepted);
                    }
                    Err(verdict) => result = ResultOf::Verdict(verdict),
                }
            }
            Restore => {
                if let Some((carrier, mut carried)) = self.held.take() {
                    result = match self.engine.restore_posted(carrier) {
                        Ok(()) => {
                            if self.legacy_stamps.is_some() {
                                let index = carried.len();
                                let arrival = self
                                    .stamps()
                                    .and_then(|stamps| stamps.get(index))
                                    .and_then(|stamp| Self::fields(stamp).0);
                                for entry in &mut self.expected {
                                    entry.arrival = arrival;
                                }
                            }
                            carried.append(&mut self.expected);
                            self.expected = carried;
                            self.legacy_stamps = None;
                            ResultOf::Verdict(Verdict::Accepted)
                        }
                        Err((verdict, carrier)) => {
                            self.held = Some((carrier, carried));
                            ResultOf::Verdict(verdict)
                        }
                    };
                }
            }
            Run => {
                let before = self.engine.turns(0).len() as u64;
                let event = self.expected.pop_front();
                let dirty = self.legacy_stamps.is_some();
                let verdict = self.engine.run();
                self.restamped();
                let turns = self.engine.turns(before);
                if let Some(entry) = event {
                    for turn in &turns {
                        if !dirty {
                            assert_eq!(
                                turn.arrival.map(Arrival::ms),
                                entry.arrival,
                                "I3: dispatch changed arrival"
                            );
                        }
                        if !entry.wake && !entry.secure {
                            assert_eq!(
                                turn.cause,
                                Cause::Event(entry.event.clone()),
                                "I3: dispatch changed event or shown target"
                            );
                        }
                    }
                } else {
                    assert_eq!(verdict, Verdict::Idle, "I1: empty FIFO did work");
                }
                result = ResultOf::Verdict(verdict);
            }
            Arm => {
                self.arm = self.ports.arm.and_then(|arm| arm(&mut self.engine));
                result = ResultOf::Deadline(self.arm.map(|arm| arm.time.at_ms));
            }
            Wake => {
                if let (Some(arm), Some(wake)) = (self.arm, self.ports.wake) {
                    let at = arm.time.at_ms;
                    let verdict = wake(&mut self.engine, arm, at);
                    if verdict == Verdict::Queued {
                        let event = self.engine.at.queue.back().unwrap().clone();
                        assert!(
                            matches!(event, Event::Clock { .. }),
                            "I3: wake has a clock record"
                        );
                        self.admits(event, None, Some(at), false, true);
                    }
                    result = ResultOf::Verdict(verdict);
                }
            }
            Reset => {
                let held = self.held.take();
                *self = Self::boot(
                    self.app.clone(),
                    self.ports(),
                    self.field_policy,
                    self.native,
                    true,
                );
                self.held = held;
            }
            Checkpoint | Reopen | Take | LegacyTake => {}
        }
        result
    }

    fn reopen(&self) -> Self {
        // The journal replays before a publisher starts capturing new shown identities.
        let mut fresh = Self::boot(
            self.app.clone(),
            self.ports(),
            self.field_policy,
            self.native,
            false,
        );
        for turn in self.engine.turns(1) {
            let verdict = match turn.cause {
                Cause::Event(event) => fresh.engine.replay_event(event, turn.arrival),
                Cause::ClockFired(firing) => fresh.engine.replay_clock_step(&firing),
                cause => panic!("unexpected journal entry {cause:?}"),
            };
            assert_eq!(verdict, turn.verdict, "I4: journal replay verdict");
        }
        fresh.identity = fresh
            .ports
            .capture
            .map(|capture| capture(&mut fresh.engine));
        fresh.at = self.at;
        fresh
    }
}

fn fixture() -> std::rc::Rc<Compiled> {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app.contract");
    std::fs::write(
        &app,
        r#"component App
  state count = 0
  action add
    count = count + 1
  action edit(value: string)
    count = count + 1
  task timer mount
    every(10, add)
  view
    column
      button "Add" press=add testId="press"
      input value="" input=edit testId="plain" aria-label="Plain"
      input type="password" value="" input=edit testId="secure" aria-label="Password"
"#,
    )
    .unwrap();
    std::rc::Rc::new(Compiled::new(&app).unwrap())
}

fn sequences<S: Answering>(
    selection: &str,
    ports: impl Fn() -> Endpoints<S>,
    field_policy: fn(&mut Interim<S>),
    native: bool,
) where
    Interim<S>: Engine,
{
    let app = fixture();
    let start = std::time::Instant::now();
    let mut operations = 0;
    let mut admitted = 0;
    for seed in 1..=SEEDS {
        let mut ops = Op::generated(seed);
        let context = |index: &Cell<usize>, ops: &[Op]| {
            eprintln!(
                "{selection}: seed {seed}, operation {}, {ops:?}",
                index.get()
            );
        };
        let index = Cell::new(0);
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut live = Case::boot(app.clone(), ports(), field_policy, native, true);
            for (i, &op) in ops[..WIDTH / 2].iter().enumerate() {
                index.set(i);
                admitted += usize::from(live.apply(op) == ResultOf::Verdict(Verdict::Queued));
                live.check(&live.engine.turns(0));
            }
            // A journal checkpoint records turns. Host-owned pending work stays outside it.
            let remaining = live.engine.posted_len();
            let suffix = ops.split_off(WIDTH / 2);
            ops.extend(std::iter::repeat_n(Op::Run, remaining));
            ops.extend([Op::Checkpoint, Op::Reopen]);
            ops.extend(suffix);
            for (i, &op) in ops[WIDTH / 2..WIDTH / 2 + remaining].iter().enumerate() {
                index.set(WIDTH / 2 + i);
                live.apply(op);
                live.check(&live.engine.turns(0));
            }
            live.legacy = None;
            live.held = None;
            let fork = WIDTH / 2 + remaining;
            index.set(fork);
            live.check(&live.engine.turns(0));
            index.set(fork + 1);
            let mut reopened = live.reopen();
            live.arm = None;
            reopened.check(&reopened.engine.turns(0));
            for (i, &op) in ops[fork + 2..].iter().enumerate() {
                index.set(fork + 2 + i);
                let result = live.apply(op);
                admitted += usize::from(result == ResultOf::Verdict(Verdict::Queued));
                assert_eq!(result, reopened.apply(op), "I4: subsequent verdict");
                let turns = live.engine.turns(0);
                let other = reopened.engine.turns(0);
                live.check(&turns);
                reopened.check(&other);
                assert!(
                    turns
                        .iter()
                        .map(|t| t.arrival)
                        .eq(other.iter().map(|t| t.arrival)),
                    "I4: subsequent arrivals"
                );
            }
        }));
        if let Err(error) = run {
            context(&index, &ops);
            std::panic::resume_unwind(error);
        }
        operations += ops.len();
    }
    assert!(
        admitted >= SEEDS as usize,
        "{selection}: {admitted} admissions across {SEEDS} sequences, expected at least {SEEDS}"
    );
    eprintln!(
        "{selection}: {SEEDS} sequences, {operations} operations, {admitted} admitted, {:?}",
        start.elapsed()
    );
}

#[test]
fn a_raw_edit_keeps_its_field_predicate_when_taken() {
    let mut case = Case::<Declared>::boot(fixture(), Endpoints::default(), |_| {}, false, true);
    assert_eq!(
        case.apply(Op::PlainEdit),
        ResultOf::Verdict(Verdict::Queued)
    );
    case.check(&case.engine.turns(0));
    assert_eq!(case.apply(Op::Take), ResultOf::Verdict(Verdict::Accepted));
    case.check(&case.engine.turns(0));
}

#[test]
fn a_legacy_drain_leaves_no_pending_arrival_after_reopen() {
    let mut live = Case::<CapturedInputs<true, false>>::boot(
        fixture(),
        Endpoints::default(),
        |_| {},
        false,
        true,
    );
    assert_eq!(live.apply(Op::Forward), ResultOf::Verdict(Verdict::Queued));
    live.check(&live.engine.turns(0));
    assert_eq!(live.apply(Op::LegacyDrain), ResultOf::Yes(true));
    live.check(&live.engine.turns(0));
    let mut reopened = live.reopen();
    assert_eq!(
        reopened.apply(Op::Backward),
        ResultOf::Verdict(Verdict::Queued)
    );
    assert_eq!(live.apply(Op::Backward), ResultOf::Verdict(Verdict::Queued));
    assert_eq!(live.apply(Op::Run), reopened.apply(Op::Run));
    assert_eq!(live.engine.turns(1), reopened.engine.turns(1));
}

#[test]
fn generated_posted_sequences() {
    sequences::<Declared>("no clock", Endpoints::default, |_| {}, false);
    sequences(
        "clock",
        || Endpoints::<CapturedInputs<true, false>> {
            capture: None,
            arm: Some(Deadlines::armed_deadline),
            wake: Some(Deadlines::post_deadline),
        },
        |_| {},
        false,
    );
    sequences(
        "shown",
        || Endpoints::<CapturedInputs<false, true>> {
            capture: Some(ShownInputs::shown_identity),
            arm: None,
            wake: None,
        },
        |_| {},
        false,
    );
    sequences(
        "clock and shown",
        || Endpoints::<CapturedInputs<true, true>> {
            capture: Some(ShownInputs::shown_identity),
            arm: Some(Deadlines::armed_deadline),
            wake: Some(Deadlines::post_deadline),
        },
        |_| {},
        false,
    );
}

#[cfg(exact_native)]
#[test]
fn generated_field_policy_sequences() {
    sequences::<Declared>(
        "native fields",
        Endpoints::default,
        Interim::install_field_policy,
        true,
    );
    sequences(
        "native fields with clock and shown",
        || Endpoints::<CapturedInputs<true, true>> {
            capture: Some(ShownInputs::shown_identity),
            arm: Some(Deadlines::armed_deadline),
            wake: Some(Deadlines::post_deadline),
        },
        Interim::install_field_policy,
        true,
    );
}

#[cfg(exact_native)]
#[test]
fn stamp_privacy_is_independent_of_publisher() {
    let publishers = [
        Publisher::Ordinary,
        Publisher::Image(0),
        Publisher::Image(1),
        Publisher::Image(u32::MAX),
        #[cfg(exact_canvas_draw)]
        Publisher::Canvas,
    ];
    for publisher in publishers {
        let mut scope = posted::InputScope::new(publisher, false);
        assert!(!scope.secure());
        scope.mark_private();
        assert!(scope.secure());
        for other in publishers {
            assert_eq!(scope.issued_by(other), publisher == other);
        }
        scope.forget_privacy();
        assert!(!scope.secure());
        assert!(scope.issued_by(publisher));
    }
}
