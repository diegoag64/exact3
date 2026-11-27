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
    let seeded = Subject::open(
        &harness,
        PressMode::Posted,
        Seed::<FOREIGN_ACCEPTED>::open,
        None,
    );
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
    let seeded = Subject::open(&harness, PressMode::Posted, Seed::<WRONG_ARGS>::open, None);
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
        let seeded = Subject::open(&harness, PressMode::Posted, Seed::<KIND>::open, None);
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

fn check_child_lifetime(
    harness: &Harness,
    app: Fixture,
    tail: &str,
    model_verdict: Verdict,
    drive_visibility: bool,
    cancel: bool,
) -> Result<(), String> {
    let tail = Schedule::from_text(&format!("exact-schedule 2 {} 0\n{tail}", app as u16)).unwrap();
    let mut model = app.model();
    let mut engine = harness.subject(PressMode::Posted);
    let mut visible = true;
    for command in schedule(app, &tail.commands).commands {
        let expected = model.step(command.clone());
        match command {
            Command::Retire(_) | Command::Life { .. } => {
                assert_eq!(expected.verdict, Verdict::Accepted);
                let host = engine.host.as_mut().unwrap();
                let show = matches!(
                    command,
                    Command::Life {
                        life: Life::Active,
                        ..
                    }
                );
                assert_eq!(host.controls.contains_key("Ask"), visible);
                if show != visible && drive_visibility {
                    assert_eq!(
                        host.control(if show { "activate" } else { "retire" }),
                        Verdict::Accepted
                    );
                }
                if host.controls.contains_key("Ask") != show {
                    return Err(format!(
                        "{command:?}: published Ask visibility must be {show}"
                    ));
                }
                if cancel && !show {
                    assert_eq!(host.control("cancelPrimary"), Verdict::Accepted);
                }
                visible = show;
            }
            Command::Deliver { ticket, completion } => {
                assert_eq!(expected.verdict, model_verdict);
                let before = engine.observe().state[&0];
                let actual = engine.try_step(command.clone()).unwrap();
                assert_eq!(engine.not_driven(), None);
                if actual.verdict != Verdict::Accepted {
                    return Err(format!(
                        "{command:?}: root reply returned {:?}",
                        actual.verdict
                    ));
                }
                let Answer::Value(value) = completion.answer else {
                    panic!("child-lifetime schedule returns a value");
                };
                let host = engine.host.as_ref().unwrap();
                let applied = model_verdict == Verdict::Accepted;
                let kept = expected.observation.state[&0];
                assert_eq!(kept, before + if applied { value } else { 0 });
                assert_eq!(actual.observation.state[&0], before + value);
                let slot = match (app, ticket) {
                    (Fixture::RetiredReply, 2) => "again",
                    (Fixture::Overlap, 2) => "secondary",
                    (_, 1) => "primary",
                    _ => panic!("unexpected child-lifetime reply"),
                };
                assert_eq!(
                    host.effects.writes,
                    BTreeMap::from([
                        ("p0".into(), vec![(before + value).to_string()]),
                        (slot.into(), vec![format!("[{value},0,false,false]")]),
                    ])
                );
                // The applied primary reply's handler issues the root's refetch;
                // a refused reply on the model's side issues none.
                let refetch = usize::from(app == Fixture::MutationRefetch);
                let issued = |response: &Response| response.records.last().unwrap().released.len();
                assert_eq!(issued(&actual), refetch);
                assert_eq!(issued(&expected), if applied { refetch } else { 0 });
                assert_eq!(host.controls.contains_key("Ask"), visible);
                println!(
                    "{app:?} {command:?}: model {model_verdict:?}, root wrote {}, child shown {visible}",
                    before + value
                );
            }
            _ => {
                let actual = engine.try_step(command.clone()).unwrap();
                assert_eq!(expected.verdict, actual.verdict, "{command:?}");
                assert_eq!(
                    expected.observation.state, actual.observation.state,
                    "{command:?}"
                );
            }
        }
        assert!(
            engine.problems().is_empty(),
            "{command:?}: {:?}",
            engine.problems()
        );
    }
    Ok(())
}

#[test]
fn removing_a_sender_leaves_root_replies_live() {
    let findings: toml::Value = include_str!("../findings.toml").parse().unwrap();
    let mut pinned = vec![];
    for row in findings["contract"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        let model_refusal = match name {
            "reactivated-sender-keeps-old-root-call" => Verdict::Cancelled,
            name if name.starts_with("inactive-sender-") => Verdict::OwnerInactive,
            name if name.starts_with("retired-sender-") => Verdict::OwnerGone,
            _ => continue,
        };
        for app in row["fixtures"].as_array().unwrap() {
            let app = Fixture::from_id(app.as_integer().unwrap() as u16).unwrap();
            let harness = Harness::new(&Prepared::compile(app).unwrap()).unwrap();
            let tail = row["schedule"].as_str().unwrap();
            check_child_lifetime(&harness, app, tail, model_refusal, true, false)
                .unwrap_or_else(|reason| panic!("{name} {app:?}: {reason}"));
            let control = row["control"].as_str().unwrap();
            check_child_lifetime(&harness, app, control, Verdict::Accepted, true, false)
                .unwrap_or_else(|reason| panic!("{name} {app:?} control: {reason}"));
            // Seeds on each fixture whose hidden reply is the primary call: a
            // hiding the engine never receives, and a hiding that cancels it.
            if name.ends_with("sender-leaves-root-call") || name.ends_with("pressed-root-call") {
                let skipped =
                    check_child_lifetime(&harness, app, tail, model_refusal, false, false);
                assert!(
                    skipped
                        .unwrap_err()
                        .ends_with("published Ask visibility must be false")
                );
                let cancelled =
                    check_child_lifetime(&harness, app, tail, model_refusal, true, true);
                assert!(
                    cancelled
                        .unwrap_err()
                        .ends_with("root reply returned Cancelled")
                );
            }
            pinned.push((name, app));
        }
    }
    println!("pinned {pinned:?}");
    assert_eq!(pinned.len(), 11);
}

fn one_mutation_slot(prepared: &Prepared, app: Fixture) -> Harness {
    use contract_syntax::{Stmt, parse};

    let (action_name, slot) = match app {
        Fixture::RetiredReply => ("a0", "primary"),
        Fixture::MutationRefetch => ("requestRead", "secondary"),
        _ => unreachable!("one-slot schedules use the mutation fixtures"),
    };
    let mut file = parse(Prepared::source(app)).unwrap();
    let action = file.components[0]
        .actions
        .iter_mut()
        .find(|action| action.name == action_name)
        .unwrap();
    let Some(Stmt::If {
        then, otherwise, ..
    }) = action.body.first_mut()
    else {
        panic!("the comparison fixture chooses a slot at {action_name}");
    };
    for (branch, expected) in [(&*then, "again"), (&*otherwise, slot)] {
        let [Stmt::Send { target, .. }] = branch.as_slice() else {
            panic!("one send per branch of {action_name}");
        };
        assert_eq!(target, expected);
    }
    let send = std::mem::take(otherwise);
    action.body.splice(..1, send);
    Harness::from_file(prepared, app, file).unwrap()
}

type ReplyState = (Verdict, [i64; 3]);

fn same_slot_trace(
    harness: &Harness,
    app: Fixture,
    tail: &str,
) -> (Vec<ReplyState>, Vec<ReplyState>) {
    let tail = Schedule::from_text(&format!("exact-schedule 2 {} 0\n{tail}", app as u16)).unwrap();
    let mut model = app.model();
    let mut engine = harness.subject(PressMode::Posted);
    let mut model_replies = vec![];
    let mut engine_replies = vec![];
    for command in schedule(app, &tail.commands).commands {
        let expected = model.step(command.clone());
        let actual = engine.try_step(command.clone()).unwrap();
        assert!(
            engine.problems().is_empty(),
            "{command:?}: {:?}",
            engine.problems()
        );
        if matches!(command, Command::Deliver { .. }) {
            assert_eq!(engine.not_driven(), None, "{command:?}");
            let read = |response: Response| {
                (
                    response.verdict,
                    [0, 1, 2].map(|slot| response.observation.state[&slot]),
                )
            };
            model_replies.push(read(expected));
            engine_replies.push(read(actual));
        } else if command == Command::Drop(1) {
            assert_eq!(expected.verdict, Verdict::Dropped);
            assert_eq!(engine.not_driven(), Some("issued call has already settled"));
        } else {
            assert_eq!(expected.verdict, actual.verdict, "{command:?}");
            assert_eq!(
                expected.observation.state, actual.observation.state,
                "{command:?}"
            );
            if matches!(command, Command::Call { .. } | Command::Drain) {
                assert_eq!(engine.not_driven(), None, "{command:?}");
                assert_eq!(
                    expected.records.last().unwrap().released,
                    actual.records.last().unwrap().released
                );
            }
        }
    }
    (model_replies, engine_replies)
}

#[test]
fn original_same_slot_mutation_schedules() {
    use Verdict::{Accepted, Cancelled};

    let findings: toml::Value = include_str!("../findings.toml").parse().unwrap();
    for (name, app, pins) in [
        (
            "replacement-mutation-releases-one-live-call",
            Fixture::RetiredReply,
            [
                (
                    vec![(Accepted, [1, 0, 0]), (Accepted, [2, 0, 0])],
                    vec![(Cancelled, [0, 0, 0]), (Accepted, [1, 0, 0])],
                ),
                (
                    vec![(Cancelled, [0, 0, 0]), (Accepted, [1, 0, 0])],
                    vec![(Cancelled, [0, 0, 0]), (Accepted, [1, 0, 0])],
                ),
            ],
        ),
        (
            "refetch-replaces-occupied-secondary",
            Fixture::MutationRefetch,
            [
                (
                    vec![
                        (Accepted, [0, 1, 1]),
                        (Accepted, [-1, 1, 1]),
                        (Accepted, [0, 1, 1]),
                    ],
                    vec![
                        (Accepted, [0, 1, 1]),
                        (Cancelled, [0, 1, 1]),
                        (Accepted, [1, 1, 1]),
                    ],
                ),
                (
                    vec![
                        (Accepted, [0, 1, 1]),
                        (Accepted, [0, 1, 2]),
                        (Accepted, [1, 1, 2]),
                    ],
                    vec![
                        (Accepted, [0, 1, 1]),
                        (Cancelled, [0, 1, 1]),
                        (Accepted, [1, 1, 1]),
                    ],
                ),
            ],
        ),
    ] {
        let row = findings["contract"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"].as_str() == Some(name))
            .expect(name);
        let [alternate] = row["alternatives"].as_array().unwrap().as_slice() else {
            panic!("{name} must declare both schedules");
        };
        let primary = row["schedule"].as_str().unwrap();
        let prepared = Prepared::compile(app).unwrap();
        let one_slot = one_mutation_slot(&prepared, app);
        for (tail, pin) in [primary, alternate.as_str().unwrap()]
            .into_iter()
            .zip(&pins)
        {
            let actual = same_slot_trace(&one_slot, app, tail);
            assert_eq!(&actual, pin, "{name}");
            println!("{name}: model {:?}, engine {:?}", actual.0, actual.1);
        }

        // Replacing the intended same-slot program with the separate-slot control
        // changes the actual first reply and is refused by the same trace pin.
        let independent = Harness::new(&prepared).unwrap();
        let seed = same_slot_trace(&independent, app, primary);
        assert_eq!(seed.0, pins[0].0, "{name}: unchanged model schedule");
        assert_eq!(seed.1, seed.0, "{name}: both independent replies ran");
        assert_ne!(seed, pins[0], "{name}: slot-splitting seed escaped");
    }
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
        let inert = Subject::open(&harness, PressMode::Posted, Seed::<INERT>::open, None);
        let accepts = Subject::open(&harness, PressMode::Posted, Seed::<ACCEPTS>::open, None);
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

/// The shared laws replay a synchronous press against a synchronous-press
/// witness, and a press posted under a posted-press one. Each schedule is the
/// shortest that failed its law while the barrier ran under a posted witness.
#[test]
fn synchronous_presses_keep_the_shared_laws() {
    use exact_explore::{Law, replay};
    let app = Fixture::Counter;
    let harness = Harness::new(&Prepared::compile(app).unwrap()).unwrap();
    let case = |tail: &str| {
        let text = format!("exact-schedule 2 {} 0\n{tail}", app as u16);
        schedule(app, &Schedule::from_text(&text).unwrap().commands)
    };
    let barrier = |mode| {
        let mut subject = harness.subject(mode);
        subject.press = PressMode::Synchronous;
        subject
    };
    for (tail, law) in [
        ("call Press 3 0", Law::FreshEvaluation),
        ("call post 3 0\ncall Press 3 0", Law::SynchronousOrder),
        ("refuse\ncall Press 3 0", Law::PressEquivalence),
    ] {
        let case = case(tail);
        assert_eq!(replay(&|mode| harness.subject(mode), &case), None, "{tail}");
        let seeded = replay(&barrier, &case).map(|failure| failure.law);
        assert_eq!(
            seeded,
            Some(law),
            "{tail}: the barrier under a posted witness"
        );
    }
    // A barrier that settles two turns advances two revisions, as posting both does.
    let merged = |mode| {
        let activity =
            |seed: &mut Seed<MERGED_TURNS>, activity| seed.0.post_session_activity(activity);
        Subject::open(&harness, mode, Seed::<MERGED_TURNS>::open, Some(activity))
    };
    let seeded = replay(&merged, &case("call post 3 0\ncall Press 3 0"));
    assert_eq!(
        seeded.map(|failure| failure.law),
        Some(Law::PressEquivalence)
    );
}

const INERT: u8 = 0;
const ACCEPTS: u8 = 1;
const WRONG_ARGS: u8 = 2;
const FOREIGN_ACCEPTED: u8 = 3;
const WRONG_DEADLINE: u8 = 4;
const WRONG_WRITES: u8 = 5;
const MISSING_PUBLICATION: u8 = 6;
const MERGED_TURNS: u8 = 7;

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
        if KIND == MERGED_TURNS
            && let Some((_, earlier)) = turns.split_last_mut()
        {
            earlier.iter_mut().for_each(|turn| turn.writes.clear());
        }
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

#[test]
fn child_device_facts_share_root_resources() {
    use contract_syntax::parse;

    let source = |viewport: &str, extra: &str| {
        format!(
            r#"shape Viewport
  width: number
shape Page
  onLine: bool

component App
  view
    column
      Child(id="first")
      Child(id="second")

component Child
  props
    id: string
  resource viewport = {viewport}() as shape Viewport
  resource page = exactPage() as shape Page
{extra}  view
    text `${{viewport.width}}/${{page.onLine}}` testId=id
"#
        )
    };
    let file = parse(&source("exactViewport", "")).unwrap();
    let checked = contract_types::check(&file, contract_lower::tags::style).unwrap();
    let hoisted: Vec<_> = checked
        .expanded
        .root
        .resources
        .iter()
        .map(|resource| (resource.name.as_str(), resource.source.as_str()))
        .collect();
    assert_eq!(
        hoisted,
        [
            ("viewport@Child", "exactViewport"),
            ("page@Child", "exactPage"),
        ]
    );

    let analysis = contract_analyze::check(&checked).unwrap();
    let plan = contract_lower::lower(&checked, &analysis, None).unwrap();
    assert_eq!(plan.resources.len(), 2, "two children share the two facts");
    let mut engine = fixture::open(&plan.encode(), 100);
    engine.open("/").unwrap();
    let body = |engine: &mut Shipping, id: &str| {
        let Answered::Node(Some(node)) =
            engine.sync(Question::Find { test_id: id.into() }).unwrap()
        else {
            panic!("missing child {id}");
        };
        let Answered::Texts(text) = engine.sync(Question::Text { node }).unwrap() else {
            panic!("no text for child {id}");
        };
        text
    };
    for id in ["first", "second"] {
        assert_eq!(body(&mut engine, id), ["390/true"]);
    }
    assert_eq!(
        engine.resize(Viewport {
            width: 620.0,
            ..exact_engine_interim::DEFAULT_VIEWPORT
        }),
        Verdict::Accepted
    );
    for id in ["first", "second"] {
        assert_eq!(body(&mut engine, id), ["620/true"]);
    }
    assert!(
        engine.take_calls().is_empty(),
        "device facts open no app-source call"
    );

    for (viewport, declaration) in [
        ("load", ""),
        ("exactViewport", "  mutation sent as shape string\n"),
        (
            "exactViewport",
            "  task wake mount\n    after(1, step)\n  action step\n    focus(id)\n",
        ),
    ] {
        let file = parse(&source(viewport, declaration)).unwrap();
        let error = contract_types::check(&file, contract_lower::tags::style)
            .err()
            .expect("child work must be refused");
        assert_eq!(error.id, "type-child-resource", "{error:?}");
    }
}
