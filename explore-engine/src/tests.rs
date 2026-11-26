use super::*;
use exact_engine_api::*;
use exact_explore_runner::{Prepared, differential::schedules};

fn schedule(app: Fixture, tail: &[Command]) -> Schedule {
    Schedule {
        scenario: app as u16,
        seed: 0,
        commands: [app.setup(), tail.to_vec()].concat(),
    }
}

const REPLY: Completion = Completion {
    sequence: 0,
    answer: Answer::Value(1),
};

#[test]
fn rejects_reply_without_issued_capability() {
    let app = Fixture::RetiredReply;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let case = schedule(
        app,
        &[
            Command::ForeignDelivery {
                session: 101,
                ticket: 1,
                completion: REPLY,
            },
            Command::Deliver {
                ticket: 1,
                completion: REPLY,
            },
        ],
    );
    let mut engine = harness.subject(PressMode::Posted);
    for command in app.setup() {
        engine.try_step(command).unwrap();
    }
    let offset = app.setup().len();
    let response = engine.try_step(case.commands[offset].clone()).unwrap();
    assert_eq!(engine.not_driven(), None);
    assert_eq!(response.verdict, Verdict::WrongSession);
    assert_eq!(response.observation.state[&0], 0);
    let response = engine.try_step(case.commands[offset + 1].clone()).unwrap();
    assert_eq!(response.verdict, Verdict::Accepted);
    assert_eq!(response.observation.state[&0], 1);
    let observed = harness.compare(&prepared, &case);
    assert!(observed.differences.is_empty(), "{observed:?}");
    let seeded = Subject::open(&harness, PressMode::Posted, Seed::<FOREIGN_ACCEPTED>::open);
    let report = harness.compare_on(&prepared, &case, seeded);
    assert_eq!(report.differences.len(), 1, "{report:?}");
    assert_eq!(report.differences[0].kind, "verdict/WrongSession/Accepted");
    assert_eq!(report.differences[0].step, app.setup().len());
}

#[test]
fn synchronous_find_drains_the_shown_input_queue() {
    let app = Fixture::Counter;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut host = Host::new(fixture::open(&harness.plan, 100), false);
    assert_eq!(host.action(0, false, false), Some(Verdict::Queued));
    assert_eq!(host.action(4, false, false), Some(Verdict::Queued));
    assert_eq!(host.state()[&0], 0);
    assert_eq!(
        host.barrier(),
        Ok(vec![Verdict::Accepted, Verdict::Accepted])
    );
    assert_eq!(host.state()[&0], 12);
    assert_eq!(host.run(), Verdict::Idle);

    let mut explicit = Host::new(fixture::open(&harness.plan, 100), false);
    for action in [0, 4] {
        assert_eq!(explicit.action(action, false, false), Some(Verdict::Queued));
        assert_eq!(explicit.run(), Verdict::Accepted);
    }
    assert_eq!(host.content, explicit.content);
}

#[test]
fn detects_wrong_call_arguments_with_unchanged_call_count() {
    let app = Fixture::Overlap;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let case = schedule(app, &[]);
    let control = harness.compare(&prepared, &case);
    assert_eq!(control.compared, 2);
    assert!(control.differences.is_empty(), "{control:?}");
    let seeded = Subject::open(&harness, PressMode::Posted, Seed::<WRONG_ARGS>::open);
    let report = harness.compare_on(&prepared, &case, seeded);
    assert_eq!(report.differences.len(), 1, "{report:?}");
    assert_eq!(report.differences[0].kind, "calls");
    assert_eq!(report.differences[0].step, case.commands.len() - 1);
}

#[test]
fn replay_checks_deadlines_writes_and_publication_independently() {
    fn check<const KIND: u8>(app: Fixture, tail: &[Command], expected: &str) {
        let prepared = Prepared::compile(app).unwrap();
        let harness = Harness::new(&prepared).unwrap();
        let case = schedule(app, tail);
        let control = harness.compare(&prepared, &case);
        assert!(
            control.differences.is_empty() && control.compared > 0,
            "{control:?}"
        );
        let seeded = Subject::open(&harness, PressMode::Posted, Seed::<KIND>::open);
        let report = harness.compare_on(&prepared, &case, seeded);
        assert_eq!(report.differences.len(), 1, "{report:?}");
        assert_eq!(report.differences[0].kind, expected);
        assert_eq!(report.differences[0].step + 1, case.commands.len());
    }
    let tail = [
        Command::Call {
            call: exact_model::Call::Posted,
            owner: 3,
            action: 0,
        },
        Command::Drain,
    ];
    check::<WRONG_DEADLINE>(Fixture::Timer, &[], "deadlines");
    check::<WRONG_WRITES>(Fixture::Counter, &tail, "writes");
    check::<MISSING_PUBLICATION>(Fixture::Counter, &tail, "content");
}

#[test]
fn hiding_a_sender_keeps_its_root_call_until_authored_cancellation() {
    let app = Fixture::RetiredReply;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut host = Host::new(fixture::open(&harness.plan, 100), false);
    assert_eq!(host.action(0, false, false), Some(Verdict::Queued));
    assert_eq!(host.run(), Verdict::Accepted);
    let issued = host.deliveries().pop().expect("published call");
    assert_eq!(host.control("retire"), Verdict::Accepted);
    assert_eq!(host.action(0, false, false), None);
    assert_eq!(host.deliver(&issued, REPLY, false, true), Verdict::Accepted);
    assert_eq!(host.state()[&0], 1);

    assert_eq!(host.control("activate"), Verdict::Accepted);
    assert_eq!(host.action(0, false, false), Some(Verdict::Queued));
    assert_eq!(host.run(), Verdict::Accepted);
    let issued = host.deliveries().pop().expect("published call");
    assert_eq!(host.control("retire"), Verdict::Accepted);
    assert_eq!(host.control("cancelPrimary"), Verdict::Accepted);
    assert_eq!(
        host.deliver(&issued, REPLY, false, true),
        Verdict::Cancelled
    );
    assert_eq!(host.state()[&0], 1);
}

#[test]
fn replay_rejects_inert_and_always_accepting_engines() {
    let app = Fixture::Counter;
    let prepared = Prepared::compile(app).unwrap();
    let harness = Harness::new(&prepared).unwrap();
    let mut refused = [0usize; 2];
    for case in schedules(&prepared, 2) {
        let real = harness.compare(&prepared, &case);
        if real.compared == 0 || !real.differences.is_empty() {
            continue;
        }
        let inert = Subject::open(&harness, PressMode::Posted, Seed::<INERT>::open);
        let accepts = Subject::open(&harness, PressMode::Posted, Seed::<ACCEPTS>::open);
        for (count, report) in refused.iter_mut().zip([
            harness.compare_on(&prepared, &case, inert),
            harness.compare_on(&prepared, &case, accepts),
        ]) {
            *count += usize::from(!report.differences.is_empty());
        }
    }
    println!("Inert and always-accepted engine refused on {refused:?} schedules");
    assert!(refused.into_iter().all(|count| count >= 100));
}

const INERT: u8 = 0;
const ACCEPTS: u8 = 1;
const WRONG_ARGS: u8 = 2;
const FOREIGN_ACCEPTED: u8 = 3;
const WRONG_DEADLINE: u8 = 4;
const WRONG_WRITES: u8 = 5;
const MISSING_PUBLICATION: u8 = 6;

struct Seed<const KIND: u8>(Shipping, bool);

impl<const KIND: u8> Seed<KIND> {
    fn open(plan: &[u8], session: u64) -> Self {
        Self(fixture::open(plan, session), false)
    }

    fn result<T>(&mut self, real: impl FnOnce(&mut Shipping) -> T, fake: T) -> T {
        if KIND >= WRONG_ARGS {
            real(&mut self.0)
        } else {
            fake
        }
    }

    fn verdict() -> Verdict {
        if KIND == ACCEPTS {
            Verdict::Accepted
        } else {
            Verdict::Idle
        }
    }
}

impl<const KIND: u8> Engine for Seed<KIND> {
    type Capability = <Shipping as Engine>::Capability;
    fn info(capability: &Self::Capability) -> CapabilityInfo {
        <Shipping as Engine>::info(capability)
    }

    fn post(&mut self, event: Event) -> Verdict {
        self.result(|e| e.post(event), Self::verdict())
    }
    fn run(&mut self) -> Verdict {
        self.1 = true;
        self.result(Engine::run, Self::verdict())
    }
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        self.result(|e| e.sync(question), Ok(Answered::Node(None)))
    }
    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict {
        let verdict = self.result(|e| e.deliver(capability, reply), Self::verdict());
        if KIND == FOREIGN_ACCEPTED && verdict == Verdict::WrongSession {
            Verdict::Accepted
        } else {
            verdict
        }
    }
    fn take_work(&mut self) -> Vec<exact_engine_api::Work<Self::Capability>> {
        self.result(Engine::take_work, vec![])
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.result(Engine::take_cancelled, vec![])
    }
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        self.result(|e| e.resize(viewport), Self::verdict())
    }
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        self.0.acknowledge(shown)
    }
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        self.result(|e| e.refuse(shown), Self::verdict())
    }
    fn take_revision(&mut self) -> Result<Option<exact_scene::Revision>, String> {
        if KIND == MISSING_PUBLICATION && self.1 {
            return Ok(None);
        }
        self.0.take_revision()
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.0.open(url)
    }
    fn url(&self) -> String {
        self.0.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        if KIND < WRONG_ARGS {
            return vec![];
        }
        let mut turns = self.0.turns(from);
        if KIND == WRONG_WRITES {
            for write in turns.iter_mut().flat_map(|turn| &mut turn.writes) {
                if write.slot == "p0" {
                    write.value = "999".into();
                }
            }
        }
        turns
    }
}

impl<const KIND: u8> ShownInputs for Seed<KIND> {
    fn shown_identity(&mut self) -> ShownIdentity {
        self.0.shown_identity()
    }
    fn post_shown(
        &mut self,
        id: ShownIdentity,
        revision: u64,
        generation: u32,
        input: impl Into<exact_engine_api::ShownInput>,
    ) -> Verdict {
        self.result(
            |e| e.post_shown(id, revision, generation, input),
            Self::verdict(),
        )
    }
}

impl<const KIND: u8> Calls for Seed<KIND> {
    fn take_calls(&mut self) -> Vec<exact_engine_api::Call<Self::Capability>> {
        let mut calls = self.result(Calls::take_calls, vec![]);
        if KIND == WRONG_ARGS
            && let Some(call) = calls.first_mut()
        {
            call.args = exact_plan::Value::list(vec![exact_plan::Value::Number(17.0)]).to_bytes();
        }
        calls
    }
}

impl<const KIND: u8> Deadlines for Seed<KIND> {
    fn live_clock(&mut self, now: Box<dyn FnMut() -> f64>) -> Verdict {
        self.result(|e| e.live_clock(now), Self::verdict())
    }
    fn deadline(&self) -> Option<Deadline> {
        if KIND >= WRONG_ARGS {
            self.0.deadline()
        } else {
            None
        }
    }
    fn armed_deadline(&mut self) -> Option<ArmedDeadline> {
        let mut arm = self.result(Deadlines::armed_deadline, None)?;
        if KIND == WRONG_DEADLINE {
            arm.time.at_ms += 1.0;
        }
        Some(arm)
    }
    fn post_deadline(&mut self, arm: ArmedDeadline, now: f64) -> Verdict {
        self.result(|e| e.post_deadline(arm, now), Self::verdict())
    }
}
