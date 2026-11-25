use exact_game_core::math::Pose;
use exact_game_core::*;
use exact_game_render_core::*;
use exact_game_scenario::*;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Args {
    rollback_cues: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct State {
    phase: u32,
    health: i32,
    x: i32,
    rect: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
struct Mark([f32; 4]);

const ROAR: CueKind = CueKind::named("roar");
components! { saved: [State], looks: [Mark], cues: [ROAR], }

struct TestGame;

impl Game for TestGame {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new().list(list()).hz(60)
    }

    fn setup(w: &mut World, _: &Args) {
        w.spawn((
            State {
                phase: 0,
                health: 200,
                x: 0,
                rect: [20.0, 20.0, 60.0, 60.0],
            },
            Transform(Pose::IDENTITY),
        ));
    }

    fn tick(w: &mut World, input: &Input, args: &Args) {
        let right = input.player(Player(0)).held("right");
        let jump = input.player(Player(1)).pressed("jump");
        let sound = input.player(Player(0)).pressed("sound");
        let mut entity = None;
        w.query::<&mut State>().for_each_entity(|e, mut state| {
            entity = Some(e);
            state.phase = 1;
            if state.health == 110 {
                state.health = 90;
            }
            if right {
                state.x += 1;
                state.rect[0] += 1.0;
                state.rect[2] += 1.0;
            }
            if jump {
                state.health = 110;
            }
        });
        if jump || sound || args.rollback_cues {
            w.cue(ROAR, entity, ());
        }
        if args.rollback_cues {
            w.emit("pulse", w.tick().0);
        }
        for message in input.messages() {
            if message.topic == "hello" {
                w.emit("reply", ());
            }
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<State>(w, |_, state, out| {
            out.look(Mark(state.rect));
        });
    }

    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(10.0)));
    }
}

static UNSAVED_TICK: AtomicU64 = AtomicU64::new(0);
static LAST_CUE_TICK: AtomicU64 = AtomicU64::new(u64::MAX);

struct UnsavedGame;

impl Game for UnsavedGame {
    type Args = ();

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(w: &mut World, _: &()) {
        w.spawn(State {
            phase: 0,
            health: 0,
            x: 0,
            rect: [0.0; 4],
        });
    }

    fn tick(w: &mut World, _: &Input, _: &()) {
        let outside = UNSAVED_TICK.fetch_add(1, Ordering::Relaxed);
        w.query::<&mut State>()
            .for_each(|mut state| state.x = outside as i32);
    }
}

struct DuplicateCueGame;

impl Game for DuplicateCueGame {
    type Args = ();

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(_: &mut World, _: &()) {}

    fn tick(w: &mut World, _: &Input, _: &()) {
        w.cue(ROAR, None, ());
        if LAST_CUE_TICK.swap(w.tick().0, Ordering::Relaxed) == w.tick().0 {
            w.cue(ROAR, None, ());
        }
    }
}

struct Marks;

impl Producer for Marks {
    fn register(&mut self, registrar: &mut Registrar<'_>) {
        registrar.name("marks");
        registrar.look::<Mark>();
        registrar.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }

    fn sync(&mut self, changes: &Changes<'_>, records: &mut Records<'_>) {
        for (owner, mark) in changes.of::<Mark>() {
            match mark {
                Some(_) => records.set(owner, 0, Draw::new(0)),
                None => {
                    records.remove(owner, 0);
                }
            }
        }
    }

    fn draw(&self, _: Role, _: &mut Pass<'_>) {}

    fn report(&self, _: &ViewMath, reported: &mut Reported<'_>) {
        reported.each(|_| Some(Placed::new([20.0, 20.0, 60.0, 60.0], 0.5)));
    }
}

struct TwoMarks;

impl Producer for TwoMarks {
    fn register(&mut self, registrar: &mut Registrar<'_>) {
        registrar.name("two marks");
        registrar.look::<Mark>();
        registrar.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }

    fn sync(&mut self, changes: &Changes<'_>, records: &mut Records<'_>) {
        for (owner, mark) in changes.of::<Mark>() {
            match mark {
                Some(_) => {
                    records.set(owner, 0, Draw::new(0).words([0, 0]));
                    records.set(owner, 1, Draw::new(1).words([1, 0]));
                }
                None => {
                    records.remove(owner, 0);
                    records.remove(owner, 1);
                }
            }
        }
    }

    fn draw(&self, _: Role, _: &mut Pass<'_>) {}

    fn report(&self, _: &ViewMath, reported: &mut Reported<'_>) {
        reported.each(|posed| {
            Some(Placed::new(
                if posed.record.words[0] == 0 {
                    [20.0, 20.0, 40.0, 40.0]
                } else {
                    [40.0, 20.0, 120.0, 40.0]
                },
                0.5,
            ))
        });
    }
}

struct RoundedMarks;

impl Producer for RoundedMarks {
    fn register(&mut self, registrar: &mut Registrar<'_>) {
        registrar.name("rounded marks");
        registrar.look::<Mark>();
        registrar.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }

    fn sync(&mut self, changes: &Changes<'_>, records: &mut Records<'_>) {
        for (owner, mark) in changes.of::<Mark>() {
            match mark {
                Some(_) => records.set(owner, 0, Draw::new(0)),
                None => {
                    records.remove(owner, 0);
                }
            }
        }
    }

    fn draw(&self, _: Role, _: &mut Pass<'_>) {}

    fn report(&self, _: &ViewMath, reported: &mut Reported<'_>) {
        reported.each(|_| Some(Placed::new([0.0, 0.0, 1.75, 1.5], 0.5)));
    }
}

fn renderer() -> Renderer {
    let mut renderer = Renderer::new(Default::default(), 0, 7);
    renderer.add(Marks);
    renderer
}

fn two_marks_renderer() -> Renderer {
    let mut renderer = Renderer::new(Default::default(), 0, 8);
    renderer.add(TwoMarks);
    renderer
}

fn rounded_marks_renderer() -> Renderer {
    let mut renderer = Renderer::new(Default::default(), 0, 9);
    renderer.add(RoundedMarks);
    renderer
}

fn entity() -> Entity {
    Entity {
        index: 0,
        generation: 0,
    }
}

fn phase_fight(world: &Read<'_>) -> ConditionValue {
    let phase = world.require::<State>(entity()).phase;
    ConditionValue::new(phase == 1, format!("phase={phase}"))
}

fn boss_low(world: &Read<'_>) -> ConditionValue {
    let health = world.require::<State>(entity()).health;
    ConditionValue::new(health < 100, format!("health={health}"))
}

fn boss_dead(world: &Read<'_>) -> ConditionValue {
    let health = world.require::<State>(entity()).health;
    ConditionValue::new(health == 0, format!("health={health}"))
}

fn tick_two(world: &Read<'_>) -> ConditionValue {
    ConditionValue::new(world.tick().0 >= 2, format!("tick={}", world.tick().0))
}

fn tick_one_only(world: &Read<'_>) -> ConditionValue {
    ConditionValue::new(world.tick() == Tick(1), format!("tick={}", world.tick().0))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct PauseArgs {
    paused: bool,
}

struct PauseGame;

impl Game for PauseGame {
    type Args = PauseArgs;

    fn registration() -> Registration {
        Registration::new().pause("paused")
    }

    fn setup(_: &mut World, _: &PauseArgs) {}

    fn tick(_: &mut World, _: &Input, _: &PauseArgs) {}
}

struct VanishingCamera;

impl Game for VanishingCamera {
    type Args = ();

    fn registration() -> Registration {
        Registration::new()
    }

    fn setup(_: &mut World, _: &()) {}

    fn tick(_: &mut World, _: &Input, _: &()) {}

    fn view(world: &Read, view: &mut ViewTick) {
        if world.tick() == Tick(0) {
            view.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(10.0)));
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct PausedLookArgs {
    paused: bool,
}

struct PausedLookGame;

impl Game for PausedLookGame {
    type Args = PausedLookArgs;

    fn registration() -> Registration {
        Registration::new().list(list()).pause("paused")
    }

    fn setup(w: &mut World, _: &PausedLookArgs) {
        w.spawn((
            State {
                phase: 0,
                health: 200,
                x: 0,
                rect: [20.0, 20.0, 60.0, 60.0],
            },
            Transform(Pose::IDENTITY),
        ));
    }

    fn tick(_: &mut World, _: &Input, _: &PausedLookArgs) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<State>(w, |_, state, out| {
            out.look(Mark(state.rect));
        });
    }

    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(10.0)));
    }
}

struct SizeUsingView;

impl Game for SizeUsingView {
    type Args = ();

    fn registration() -> Registration {
        Registration::new()
    }

    fn setup(_: &mut World, _: &()) {}

    fn tick(_: &mut World, _: &Input, _: &()) {}

    fn view(_: &Read, view: &mut ViewTick) {
        let _ = exact_game_camera::safe_rect(view.size_points(), view.safe_area());
        view.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(10.0)));
    }
}

struct StoppingGame;

impl Game for StoppingGame {
    type Args = PauseArgs;

    fn registration() -> Registration {
        Registration::new().list(list()).pause("paused")
    }

    fn setup(_: &mut World, _: &PauseArgs) {}

    fn tick(w: &mut World, _: &Input, _: &PauseArgs) {
        w.cue(ROAR, None, ());
        w.emit("pulse", w.tick().0);
    }
}

fn stopping_start(pause_at: u64) -> Start {
    let mut sim = Sim::new::<StoppingGame>(PauseArgs::default(), 1, Identity::default()).unwrap();
    sim.input(InputEvent {
        at: Tick(pause_at),
        player: Player(0),
        kind: InputKind::Arguments(data::encode(&PauseArgs { paused: true })),
    })
    .unwrap();
    Start::save(sim.save())
}

fn base_start(args: Args) -> Start {
    let sim = Sim::new::<TestGame>(args, 7, Identity::default()).unwrap();
    Start::save(sim.save())
        .view(ViewStart::new(3, 100.0, 100.0, 1.0).safe_area(10.0, 10.0, 10.0, 10.0))
        .player(PlayerStart::new(Player(0), &["right", "sound"]))
        .player(PlayerStart::new(Player(1), &["jump"]))
}

fn passing() -> Scenario {
    Scenario::new("boss falls below half", base_start(Args::default()))
        .renderer(renderer)
        .step(Step::Wait {
            condition: Condition::new("phase is fight", phase_fight),
            at_most: 600,
        })
        .step(Step::Hold {
            player: Player(0),
            action: "right".into(),
            ticks: 2,
        })
        .step(Step::Press {
            player: Player(1),
            action: "jump".into(),
        })
        .step(Step::Wait {
            condition: Condition::new("boss health below 100", boss_low),
            at_most: 20,
        })
        .expect(Expect::Look(
            exact_game_scenario::Look::entity(entity(), 3)
                .inside_view()
                .inside_safe_area()
                .at_least(40.0, 40.0),
        ))
        .expect(Expect::Cue {
            kind: "roar".into(),
            source: Some(entity()),
            count: 1,
            range: JournalRange::SinceTicks(60),
        })
        .expect(Expect::Budget(Budget {
            kind: BudgetKind::RowsWritten,
            at_most: 4_000,
        }))
        .expect(Expect::Pin(Pin::default()))
}

#[test]
fn seeded_dropped_example_line_is_refused() {
    let report = passing().run::<TestGame>();
    report.assert();
    assert_eq!(report.lines.len(), 8);
    if cfg!(debug_assertions) {
        assert_eq!(report.summary.passed, 8);
    } else {
        assert_eq!(report.summary.passed, 7);
        assert_eq!(report.summary.unverified, 1);
    }
    assert!(report.lines.iter().all(|line| !line.seen.is_empty()));
    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    assert_eq!(report.pins[0].evidence.target, "aarch64-apple-darwin");
    #[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
    assert_eq!(report.pins[0].evidence.target, "wasm32-wasip1");
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    assert_eq!(report.pins[0].evidence.target, "wasm32-unknown-unknown");
}

#[test]
fn seeded_wrong_expectation_diagnostics_are_refused() {
    let world = Scenario::new("false world", base_start(Args::default()))
        .renderer(renderer)
        .expect(Expect::World(Condition::new("boss dead", boss_dead)))
        .run::<TestGame>();
    assert_eq!(world.lines[0].status, Status::Failed);
    assert!(world.lines[0].seen.contains("health=200"));
    #[cfg(not(target_arch = "wasm32"))]
    {
        let panic = std::panic::catch_unwind(|| world.assert()).unwrap_err();
        let panic = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap();
        assert!(panic.contains("scenario `false world`"));
    }

    let cue = Scenario::new("missing cue", base_start(Args::default()))
        .renderer(renderer)
        .step(Step::Advance(1))
        .expect(Expect::Cue {
            kind: "roar".into(),
            source: None,
            count: 1,
            range: JournalRange::SinceLastStep,
        })
        .run::<TestGame>();
    assert_eq!(cue.lines[1].status, Status::Failed);
    assert!(cue.lines[1].seen.contains("saw 0"));

    let doubled = Scenario::new(
        "double cue",
        base_start(Args {
            rollback_cues: true,
        }),
    )
    .step(Step::Advance(2))
    .expect(Expect::Cue {
        kind: "roar".into(),
        source: Some(entity()),
        count: 1,
        range: JournalRange::SinceLastStep,
    })
    .run::<TestGame>();
    assert_eq!(doubled.lines[1].status, Status::Failed);
    assert!(doubled.lines[1].seen.contains("saw 2"));

    let look = Scenario::new("unsafe look", base_start(Args::default()))
        .renderer(renderer)
        .expect(Expect::Look(
            exact_game_scenario::Look::entity(entity(), 3)
                .inside_safe_area()
                .at_least(80.0, 80.0),
        ))
        .run::<TestGame>();
    assert_eq!(look.lines[0].status, Status::Failed);
    assert!(look.lines[0].seen.contains("inside safe"));

    let small = Start::save(
        Sim::new::<TestGame>(Args::default(), 7, Identity::default())
            .unwrap()
            .save(),
    )
    .view(ViewStart::new(3, 50.0, 50.0, 1.0).safe_area(10.0, 10.0, 10.0, 10.0));
    let outside = Scenario::new("outside view", small)
        .renderer(renderer)
        .expect(Expect::Look(
            exact_game_scenario::Look::entity(entity(), 3).inside_view(),
        ))
        .run::<TestGame>();
    assert_eq!(outside.lines[0].status, Status::Failed);
    assert!(outside.lines[0].seen.contains("inside view false"));

    let budget = Scenario::new("small budget", base_start(Args::default()))
        .renderer(renderer)
        .step(Step::Advance(1))
        .expect(Expect::Budget(Budget {
            kind: BudgetKind::RowsWritten,
            at_most: 0,
        }))
        .run::<TestGame>();
    assert_eq!(
        budget.lines[1].status,
        if cfg!(debug_assertions) {
            Status::Failed
        } else {
            Status::Unverified
        }
    );

    let expected = Sim::new::<TestGame>(Args::default(), 8, Identity::default())
        .unwrap()
        .save();
    let pin = Scenario::new("moved pin", base_start(Args::default()))
        .renderer(renderer)
        .expect(Expect::Pin(Pin {
            world: Some(0),
            emitted: Some(0),
            state: Some(expected),
        }))
        .run::<TestGame>();
    assert_eq!(pin.lines[0].status, Status::Failed);
    assert!(pin.lines[0].seen.contains("first difference"));
}

#[test]
fn seeded_expectation_cannot_advance_the_clock() {
    fn accepts_only_read(_: fn(&Read<'_>) -> ConditionValue) {}
    accepts_only_read(boss_low);
    let report = Scenario::new("read only", base_start(Args::default()))
        .expect(Expect::World(Condition::new("boss low", boss_low)))
        .run::<TestGame>();
    assert_eq!(report.stopped_at, Tick(0));
}

#[test]
fn paused_worlds_fail_advances_and_waits_without_panicking() {
    let paused = Start::new(&PauseArgs { paused: true }, 1, Identity::default());
    let one = Scenario::new("paused one", paused.clone())
        .step(Step::Advance(1))
        .run::<PauseGame>();
    assert_eq!(one.stopped_at, Tick(0));
    assert_eq!(one.lines[0].status, Status::Failed);
    assert!(one.lines[0].seen.contains("world is paused"));
    assert!(one.lines[0].seen.contains("resume"));

    let mut sim = Sim::new::<PauseGame>(PauseArgs::default(), 1, Identity::default()).unwrap();
    sim.step(5);
    sim.set_args(PauseArgs { paused: true });
    let eight = Scenario::new("paused eight", Start::save(sim.save()))
        .step(Step::Advance(8))
        .run::<PauseGame>();
    assert_eq!(eight.stopped_at, Tick(5));
    assert_eq!(eight.lines[0].status, Status::Failed);

    let wait = Scenario::new("paused wait", paused)
        .step(Step::Wait {
            condition: Condition::new("tick two", tick_two),
            at_most: 8,
        })
        .run::<PauseGame>();
    assert_eq!(wait.stopped_at, Tick(0));
    assert_eq!(wait.lines[0].status, Status::Failed);
    assert!(wait.lines[0].seen.contains("after 0 ticks"));
}

#[test]
fn paused_save_cannot_pass_an_eight_tick_advance_without_moving() {
    let mut sim = Sim::new::<PauseGame>(PauseArgs::default(), 1, Identity::default()).unwrap();
    sim.step(5);
    sim.set_args(PauseArgs { paused: true });
    let report = Scenario::new("paused save", Start::save(sim.save()))
        .step(Step::Advance(8))
        .run::<PauseGame>();
    assert_eq!(
        (report.lines[0].status, report.stopped_at),
        (Status::Failed, Tick(5))
    );
}

fn restore_look(paused: bool) -> Report {
    let start = Start::new(&PausedLookArgs { paused }, 1, Identity::default())
        .view(ViewStart::new(3, 100.0, 100.0, 1.0));
    Scenario::new("restore picture", start)
        .renderer(renderer)
        .step(Step::CheckpointRestore { ticks: 0 })
        .expect(Expect::Look(exact_game_scenario::Look::entity(entity(), 3)))
        .run::<PausedLookGame>()
}

#[test]
fn a_zero_tick_restore_republishes_a_running_worlds_picture() {
    let report = restore_look(false);
    report.assert();
    assert_eq!(report.lines[1].status, Status::Passed);
}

#[test]
fn a_zero_tick_restore_republishes_a_paused_worlds_picture() {
    let report = restore_look(true);
    report.assert();
    assert_eq!(report.lines[1].status, Status::Passed);
}

#[test]
fn save_load_continues_in_the_loaded_world_and_names_an_unsaved_difference() {
    UNSAVED_TICK.store(0, Ordering::Relaxed);
    let report = Scenario::new("unsaved state", Start::new(&(), 1, Identity::default()))
        .step(Step::advance(1))
        .step(Step::save_load())
        .step(Step::advance(1))
        .run::<UnsavedGame>();
    assert_eq!(report.lines[1].status, Status::Passed);
    assert_eq!(report.lines[2].status, Status::Failed);
    assert!(report.lines[2].seen.contains("tick 2"), "{report}");
    assert!(
        report.lines[2].seen.contains("first difference"),
        "{report}"
    );
}

#[test]
fn rollback_resimulation_delivers_each_cue_once() {
    let report = Scenario::new(
        "rollback output",
        base_start(Args {
            rollback_cues: true,
        }),
    )
    .step(Step::rollback_with(
        2,
        vec![RollbackInput::new(
            0,
            Player(0),
            InputKind::Pressed("right".into()),
        )],
    ))
    .expect(Expect::cue(
        "roar",
        Some(entity()),
        2,
        JournalRange::SinceLastStep,
    ))
    .run::<TestGame>();
    report.assert();
    let ticks: Vec<_> = report
        .journal
        .iter()
        .filter_map(|entry| match entry {
            JournalEntry::Cue { cue, .. } => Some(cue.key.tick),
            _ => None,
        })
        .collect();
    assert_eq!(ticks, [Tick(0), Tick(1)]);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_rollback_delivery_and_input_omissions_are_refused() {
    for fault in [
        ScenarioFault::DoubleFirstCueDropSecond,
        ScenarioFault::SkipRollbackInput,
    ] {
        let report = Scenario::new(
            "seeded rollback",
            base_start(Args {
                rollback_cues: true,
            }),
        )
        .inject(fault)
        .step(Step::rollback_with(
            2,
            vec![RollbackInput::new(
                0,
                Player(0),
                InputKind::Pressed("right".into()),
            )],
        ))
        .run::<TestGame>();
        assert_eq!(report.lines[0].status, Status::Failed, "{report}");
    }
}

#[test]
fn seeded_cue_emitted_again_after_restore_is_refused_at_its_tick() {
    LAST_CUE_TICK.store(u64::MAX, Ordering::Relaxed);
    let report = Scenario::new(
        "duplicate restored cue",
        Start::new(&(), 1, Identity::default()),
    )
    .step(Step::rollback(1))
    .run::<DuplicateCueGame>();
    assert_eq!(report.lines[0].status, Status::Failed);
    assert!(report.lines[0].seen.contains("tick 1"), "{report}");
}

#[test]
fn a_recorded_scenario_replays_every_checked_tick_and_reports_its_size() {
    let report = Scenario::new("record and replay", base_start(Args::default()))
        .step(Step::hold(Player(0), "right", 4))
        .step(Step::record_replay())
        .run::<TestGame>();
    report.assert();
    assert!(report.lines[1].seen.contains("capsule"), "{report}");
    assert!(report.lines[1].seen.contains("bytes"), "{report}");
    assert!(report.lines[1].seen.contains("no divergence"), "{report}");
}

#[test]
fn seeded_recorded_replay_divergence_is_refused_at_its_tick() {
    UNSAVED_TICK.store(0, Ordering::Relaxed);
    let report = Scenario::new("divergent replay", Start::new(&(), 1, Identity::default()))
        .step(Step::advance(2))
        .step(Step::record_replay())
        .run::<UnsavedGame>();
    assert_eq!(report.lines[1].status, Status::Failed);
    assert!(report.lines[1].seen.contains("tick 0"), "{report}");
}

#[test]
fn a_recording_keeps_its_original_history_across_a_load() {
    Scenario::new("loaded recording", base_start(Args::default()))
        .step(Step::advance(1))
        .step(Step::save_load())
        .step(Step::advance(1))
        .step(Step::record_replay())
        .run::<TestGame>()
        .assert();
    #[cfg(debug_assertions)]
    {
        let seeded = Scenario::new("loaded recording seed", base_start(Args::default()))
            .inject(ScenarioFault::ObserveLoadedHistory)
            .step(Step::advance(1))
            .step(Step::save_load())
            .step(Step::advance(1))
            .step(Step::record_replay())
            .run::<TestGame>();
        assert_eq!(seeded.lines[2].status, Status::Failed);
    }
}
#[test]
fn a_recording_from_a_save_includes_pending_output() {
    let mut sim = Sim::new::<TestGame>(
        Args {
            rollback_cues: true,
        },
        7,
        Identity::default(),
    )
    .unwrap();
    sim.step(1);
    let save = sim.save();
    Scenario::new("pending output", Start::save(save))
        .step(Step::record_replay())
        .run::<TestGame>()
        .assert();
    #[cfg(debug_assertions)]
    {
        let seeded = Scenario::new("pending output seed", Start::save(sim.save()))
            .inject(ScenarioFault::RecordAfterInitialDelivery)
            .step(Step::record_replay())
            .run::<TestGame>();
        assert_eq!(seeded.lines[0].status, Status::Failed);
    }
}

#[test]
fn invalid_view_facts_are_refused_before_size_using_game_code_runs() {
    let views = [
        ViewStart::new(1, -1.0, 10.0, 1.0),
        ViewStart::new(2, f32::NAN, 10.0, 1.0),
        ViewStart::new(3, 10.0, 10.0, f32::NAN),
        ViewStart::new(4, 10.0, 10.0, 1.0).safe_area(0.0, -1.0, 0.0, 0.0),
        ViewStart::new(5, 10.0, 10.0, 1.0).safe_area(f32::NAN, 0.0, 0.0, 0.0),
    ];
    let start = views
        .into_iter()
        .fold(Start::new(&(), 1, Identity::default()), Start::view);
    let report = Scenario::new("invalid view facts", start).run::<SizeUsingView>();
    assert!(matches!(report.outcome(), RunOutcome::Refused { .. }));
    assert_eq!(report.stopped_at, Tick(0));
    assert_eq!(report.refusal_details.len(), 5);
    for id in 1..=5 {
        assert!(report
            .refusal_details
            .iter()
            .any(|refusal| refusal.contains(&format!("view {id}"))));
    }
}

#[test]
fn a_failed_advance_and_wait_keep_output_from_ticks_that_ran() {
    let advance = Scenario::new("partial advance", stopping_start(1))
        .step(Step::Advance(2))
        .run::<StoppingGame>();
    assert_eq!(advance.lines[0].status, Status::Failed);
    assert_eq!(advance.stopped_at, Tick(1));
    assert_eq!(advance.journal().len(), 2);
    assert!(advance
        .journal()
        .iter()
        .all(|entry| entry.tick() == Tick(0)));

    let wait = Scenario::new("partial wait", stopping_start(1))
        .step(Step::Wait {
            condition: Condition::new("tick two", tick_two),
            at_most: 2,
        })
        .run::<StoppingGame>();
    assert_eq!(wait.lines[0].status, Status::Failed);
    assert_eq!(wait.stopped_at, Tick(1));
    assert_eq!(wait.journal().len(), 2);
    assert!(wait.journal().iter().all(|entry| entry.tick() == Tick(0)));
}

#[test]
fn a_checkpoint_step_that_stops_early_restores_before_failing() {
    let report = Scenario::new("partial checkpoint", stopping_start(2))
        .step(Step::CheckpointRestore { ticks: 8 })
        .run::<StoppingGame>();
    assert_eq!(report.lines[0].status, Status::Failed);
    assert_eq!(report.stopped_at, Tick(0));
    assert_eq!(
        Sim::load::<StoppingGame>(&report.stopping_save)
            .unwrap()
            .tick(),
        Tick(0)
    );
    assert!(report.journal().is_empty());
}

#[test]
fn a_camera_lost_at_the_expectation_is_a_failed_verdict_with_a_save() {
    let report = Scenario::new(
        "camera goes away",
        Start::new(&(), 1, Identity::default()).view(ViewStart::new(3, 100.0, 100.0, 1.0)),
    )
    .step(Step::Advance(1))
    .expect(Expect::Look(exact_game_scenario::Look::entity(entity(), 3)))
    .run::<VanishingCamera>();
    assert_eq!(report.lines[1].status, Status::Failed);
    assert!(report.lines[1].seen.contains("no camera at tick 1"));
    assert_eq!(report.stopped_at, Tick(1));
    assert_eq!(
        Sim::load::<VanishingCamera>(&report.stopping_save)
            .unwrap()
            .tick(),
        Tick(1)
    );
}

#[test]
fn a_run_that_did_not_open_is_refused_even_without_lines() {
    let missing = Scenario::named("missing").run::<NoCamera>();
    assert_eq!(missing.summary, Summary::default());
    assert!(!missing.refusal_details.is_empty());
    assert!(missing
        .to_string()
        .lines()
        .next()
        .unwrap()
        .contains("REFUSED"));
    #[cfg(not(target_arch = "wasm32"))]
    assert!(std::panic::catch_unwind(|| missing.assert()).is_err());

    let invalid = Scenario::new("bad save", Start::save(vec![1, 2, 3])).run::<NoCamera>();
    assert_eq!(invalid.summary, Summary::default());
    #[cfg(not(target_arch = "wasm32"))]
    assert!(std::panic::catch_unwind(|| invalid.assert()).is_err());
}

struct NoCamera;
impl Game for NoCamera {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

#[test]
fn preflight_lists_every_refusal_before_a_tick_runs() {
    let start = Start::new(&(), 1, Identity::default()).view(ViewStart::new(3, 10.0, 10.0, 1.0));
    let report = Scenario::new("refusals", start)
        .step(Step::Press {
            player: Player(0),
            action: "missing".into(),
        })
        .step(Step::Pointer {
            player: Player(0),
            view: 9,
            phase: PointerPhase::Down,
            point: [1.0, 1.0],
        })
        .expect(Expect::Look(exact_game_scenario::Look::entity(entity(), 3)))
        .run::<NoCamera>();
    assert_eq!(report.stopped_at, Tick(0));
    assert_eq!(report.refusal_details.len(), 3);
    assert_eq!(report.summary.refused, 3);
    assert!(report
        .refusal_details
        .iter()
        .any(|line| line.contains("no binding")));
    assert!(report
        .refusal_details
        .iter()
        .any(|line| line.contains("absent")));
    assert!(report
        .refusal_details
        .iter()
        .any(|line| line.contains("no camera")));
}

#[test]
fn preflight_collects_invalid_pointer_wait_and_view_and_accepts_unsorted_actions() {
    let start = Start::new(&Args::default(), 1, Identity::default())
        .view(ViewStart::new(3, 100.0, 100.0, 1.0))
        .view(ViewStart::new(4, 0.0, 10.0, 1.0))
        .player(PlayerStart {
            player: Player(0),
            actions: vec!["z".into(), "a".into()],
        });
    let report = Scenario::new("preflight inputs", start)
        .step(Step::Press {
            player: Player(0),
            action: "z".into(),
        })
        .step(Step::Pointer {
            player: Player(0),
            view: 3,
            phase: PointerPhase::Down,
            point: [-1.0, 4.0],
        })
        .step(Step::Pointer {
            player: Player(0),
            view: 3,
            phase: PointerPhase::Move,
            point: [f32::NAN, 4.0],
        })
        .step(Step::Wait {
            condition: Condition::new("tick two", tick_two),
            at_most: 0,
        })
        .run::<TestGame>();
    assert_eq!(report.stopped_at, Tick(0));
    assert!(!report
        .refusal_details
        .iter()
        .any(|line| line.contains("action `z`")));
    assert!(report
        .refusal_details
        .iter()
        .any(|line| line.contains("outside view 3")));
    assert!(report
        .refusal_details
        .iter()
        .any(|line| line.contains("not finite")));
    assert!(report
        .refusal_details
        .iter()
        .any(|line| line.contains("waits zero ticks")));
    assert!(report
        .refusal_details
        .iter()
        .any(|line| line.contains("zero pixels")));
}

#[test]
fn a_budget_over_no_ticks_is_unverified() {
    let report = Scenario::new("empty budget", base_start(Args::default()))
        .expect(Expect::Budget(Budget {
            kind: BudgetKind::RowsWritten,
            at_most: 0,
        }))
        .run::<TestGame>();
    assert_eq!(report.lines[0].status, Status::Unverified);
    assert!(report.lines[0].seen.contains("no tick ran"));
}

#[test]
fn seeded_unevaluable_expectation_is_never_dropped() {
    let report = Scenario::new(
        "no camera",
        Start::new(&(), 1, Identity::default()).view(ViewStart::new(3, 10.0, 10.0, 1.0)),
    )
    .expect(Expect::Look(exact_game_scenario::Look::entity(entity(), 3)))
    .run::<NoCamera>();
    assert_eq!(report.lines.len(), 1);
    assert_eq!(report.lines[0].status, Status::Refused);
}

#[test]
fn seeded_wait_that_polls_every_other_tick_is_refused_and_miss_stops_at_bound() {
    let transient = Scenario::new("transient first tick", base_start(Args::default()))
        .step(Step::Wait {
            condition: Condition::new("tick one only", tick_one_only),
            at_most: 4,
        })
        .run::<TestGame>();
    assert_eq!(transient.stopped_at, Tick(1));

    let pass = Scenario::new("first tick", base_start(Args::default()))
        .step(Step::Wait {
            condition: Condition::new("tick two", tick_two),
            at_most: 8,
        })
        .run::<TestGame>();
    assert_eq!(pass.stopped_at, Tick(2));
    assert!(pass.lines[0].seen.contains("after 2 ticks"));

    let miss = Scenario::new("wait miss", base_start(Args::default()))
        .step(Step::Wait {
            condition: Condition::new("boss dead", boss_dead),
            at_most: 3,
        })
        .run::<TestGame>();
    assert_eq!(miss.stopped_at, Tick(3));
    assert!(miss.lines[0].seen.contains("health=200"));
    assert!(miss.lines[0].seen.contains("gave up at tick 3"));
}

#[test]
fn seeded_hash_only_pin_is_refused_by_emitted_digest() {
    let quiet = Scenario::new("quiet", base_start(Args::default()))
        .step(Step::Advance(1))
        .expect(Expect::Pin(Pin::default()))
        .run::<TestGame>();
    let loud = Scenario::new("loud", base_start(Args::default()))
        .step(Step::Press {
            player: Player(0),
            action: "sound".into(),
        })
        .expect(Expect::Pin(Pin::default()))
        .run::<TestGame>();
    assert_ne!(quiet.pins[0].world, loud.pins[0].world);
    assert_ne!(quiet.pins[0].emitted, loud.pins[0].emitted);

    let wrong_emitted = quiet.pins[0].emitted;
    let checked = Scenario::new("separate digest", base_start(Args::default()))
        .step(Step::Press {
            player: Player(0),
            action: "sound".into(),
        })
        .expect(Expect::Pin(Pin {
            world: Some(loud.pins[0].world),
            emitted: Some(wrong_emitted),
            state: None,
        }))
        .run::<TestGame>();
    assert_eq!(checked.lines[1].status, Status::Failed);
    assert!(checked.lines[1]
        .seen
        .contains(&format!("{wrong_emitted:#018x}")));
    assert!(checked.lines[1]
        .seen
        .contains(&format!("{:#018x}", loud.pins[0].emitted)));
}

#[test]
fn inherited_save_and_capsule_output_is_journaled_before_lines() {
    let identity = Identity::default();
    let mut saved = Sim::new::<TestGame>(
        Args {
            rollback_cues: true,
        },
        7,
        identity,
    )
    .unwrap();
    saved.step(1);
    let from_save = Scenario::new("saved output", Start::save(saved.save()))
        .expect(Expect::Cue {
            kind: "roar".into(),
            source: Some(entity()),
            count: 1,
            range: JournalRange::SinceTicks(60),
        })
        .step(Step::Advance(1))
        .expect(Expect::Cue {
            kind: "roar".into(),
            source: Some(entity()),
            count: 1,
            range: JournalRange::SinceLastStep,
        })
        .run::<TestGame>();
    from_save.assert();
    assert_eq!(from_save.journal().len(), 4);
    assert!(from_save
        .journal()
        .iter()
        .any(|entry| matches!(entry, JournalEntry::Cue { kind, .. } if kind == "roar")));

    let mut replayed = Sim::new::<TestGame>(
        Args {
            rollback_cues: true,
        },
        7,
        identity,
    )
    .unwrap();
    let mut recorder = exact_game_replay::Recorder::start(&replayed, 1).unwrap();
    replayed.step(1);
    recorder.observe(&replayed).unwrap();
    let from_capsule = Scenario::new(
        "capsule output",
        Start::capsule(&recorder.finish().unwrap(), 1, identity),
    )
    .expect(Expect::Cue {
        kind: "roar".into(),
        source: Some(entity()),
        count: 1,
        range: JournalRange::SinceTicks(60),
    })
    .run::<TestGame>();
    from_capsule.assert();
}

#[test]
fn inherited_capsule_output_is_visible_by_its_original_tick() {
    let identity = Identity::default();
    let mut sim = Sim::new::<TestGame>(
        Args {
            rollback_cues: true,
        },
        7,
        identity,
    )
    .unwrap();
    let mut recorder = exact_game_replay::Recorder::start(&sim, 1).unwrap();
    sim.step(1);
    recorder.observe(&sim).unwrap();
    let report = Scenario::new(
        "capsule pending output",
        Start::capsule(&recorder.finish().unwrap(), 1, identity),
    )
    .expect(Expect::Cue {
        kind: "roar".into(),
        source: Some(entity()),
        count: 1,
        range: JournalRange::SinceTicks(60),
    })
    .run::<TestGame>();
    report.assert();
}

#[test]
fn look_uses_every_owner_record_and_the_rounded_view_pixels() {
    let aggregate = Scenario::new("all records", base_start(Args::default()))
        .renderer(two_marks_renderer)
        .expect(Expect::Look(
            exact_game_scenario::Look::entity(entity(), 3).inside_view(),
        ))
        .run::<TestGame>();
    assert_eq!(aggregate.lines[0].status, Status::Failed);
    assert!(aggregate.lines[0].seen.contains("[20,20,120,40]"));

    let rounded = Scenario::new(
        "rounded pixels",
        Start::new(&Args::default(), 7, Identity::default()).view(ViewStart::new(3, 1.0, 1.0, 1.5)),
    )
    .renderer(rounded_marks_renderer)
    .expect(Expect::Look(
        exact_game_scenario::Look::entity(entity(), 3).inside_view(),
    ))
    .run::<TestGame>();
    rounded.assert();
}

#[test]
fn rounded_pixel_size_not_raw_scaled_points_bounds_a_look() {
    let report = Scenario::new(
        "rounded pixel boundary",
        Start::new(&Args::default(), 7, Identity::default()).view(ViewStart::new(3, 1.0, 1.0, 1.5)),
    )
    .renderer(rounded_marks_renderer)
    .expect(Expect::Look(
        exact_game_scenario::Look::entity(entity(), 3).inside_view(),
    ))
    .run::<TestGame>();
    report.assert();
}

#[test]
fn safe_rectangle_has_an_otherwise_valid_failure_and_a_matching_control() {
    let outside = Start::save(
        Sim::new::<TestGame>(Args::default(), 7, Identity::default())
            .unwrap()
            .save(),
    )
    .view(ViewStart::new(3, 100.0, 100.0, 1.0).safe_area(30.0, 10.0, 10.0, 30.0));
    let failed = Scenario::new("outside safe only", outside)
        .renderer(renderer)
        .expect(Expect::Look(
            exact_game_scenario::Look::entity(entity(), 3)
                .inside_view()
                .inside_safe_area()
                .at_least(40.0, 40.0),
        ))
        .run::<TestGame>();
    assert_eq!(failed.lines[0].status, Status::Failed);
    assert!(failed.lines[0].seen.contains("inside view true"));
    assert!(failed.lines[0].seen.contains("inside safe false"));
    assert!(failed.lines[0].seen.contains("asked"));
    assert!(failed.lines[0]
        .seen
        .contains("view 3 rectangle [0,0,100,100]"));
    assert!(failed.lines[0].seen.contains("at least 40x40 points"));
    assert!(failed.lines[0]
        .seen
        .contains("safe rectangle [30,30,90,90]"));

    let passed = Scenario::new("inside safe", base_start(Args::default()))
        .renderer(renderer)
        .expect(Expect::Look(
            exact_game_scenario::Look::entity(entity(), 3)
                .inside_view()
                .inside_safe_area()
                .at_least(40.0, 40.0),
        ))
        .run::<TestGame>();
    passed.assert();
}

#[test]
#[cfg(debug_assertions)]
fn every_expectation_kind_leaves_the_reached_tick_unchanged() {
    let reports = [
        Scenario::new("world stays", base_start(Args::default()))
            .step(Step::Advance(2))
            .expect(Expect::World(Condition::new("tick two", tick_two)))
            .run::<TestGame>(),
        Scenario::new("cue stays", base_start(Args::default()))
            .step(Step::Advance(2))
            .expect(Expect::Cue {
                kind: "roar".into(),
                source: None,
                count: 0,
                range: JournalRange::SinceLastStep,
            })
            .run::<TestGame>(),
        Scenario::new("message stays", base_start(Args::default()))
            .step(Step::Advance(2))
            .expect(Expect::Message {
                topic: "none".into(),
                count: 0,
                range: JournalRange::SinceLastStep,
            })
            .run::<TestGame>(),
        Scenario::new("look stays", base_start(Args::default()))
            .renderer(renderer)
            .step(Step::Advance(2))
            .expect(Expect::Look(exact_game_scenario::Look::entity(entity(), 3)))
            .run::<TestGame>(),
        Scenario::new("budget stays", base_start(Args::default()))
            .step(Step::Advance(2))
            .expect(Expect::Budget(Budget {
                kind: BudgetKind::RowsWritten,
                at_most: u64::MAX,
            }))
            .run::<TestGame>(),
        Scenario::new("pin stays", base_start(Args::default()))
            .step(Step::Advance(2))
            .expect(Expect::Pin(Pin::default()))
            .run::<TestGame>(),
    ];
    for report in reports {
        report.assert();
        assert_eq!(report.stopped_at, Tick(2));
        assert_eq!(report.lines[1].status, Status::Passed);
    }
}

#[test]
fn cue_diagnostics_name_kinds_and_bound_long_lists() {
    let report = Scenario::new(
        "many cues",
        base_start(Args {
            rollback_cues: true,
        }),
    )
    .step(Step::Advance(10))
    .expect(Expect::Cue {
        kind: "missing".into(),
        source: None,
        count: 1,
        range: JournalRange::SinceLastStep,
    })
    .run::<TestGame>();
    assert_eq!(report.lines[1].status, Status::Failed);
    assert!(report.lines[1]
        .seen
        .contains("cue `roar` from entity 0v0 at tick"));
    assert!(report.lines[1].seen.contains("2 earlier cues omitted"));
}

#[test]
fn seeded_rolled_back_journal_entries_are_refused() {
    let report = Scenario::new(
        "restore",
        base_start(Args {
            rollback_cues: true,
        }),
    )
    .step(Step::CheckpointRestore { ticks: 8 })
    .expect(Expect::Cue {
        kind: "roar".into(),
        source: Some(entity()),
        count: 8,
        range: JournalRange::SinceLastStep,
    })
    .expect(Expect::Message {
        topic: "pulse".into(),
        count: 8,
        range: JournalRange::SinceLastStep,
    })
    .run::<TestGame>();
    report.assert();
}

#[test]
fn seeded_nondeterministic_report_and_broken_continuation_are_refused() {
    let first = passing().run::<TestGame>();
    let second = passing().run::<TestGame>();
    assert_eq!(first.bytes(), second.bytes());
    assert_eq!(first.stopping_save, second.stopping_save);

    let continued = Scenario::new("continued", Start::save(first.stopping_save.clone()))
        .step(Step::Advance(2))
        .expect(Expect::Pin(Pin::default()))
        .run::<TestGame>();
    let direct = passing()
        .step(Step::Advance(2))
        .expect(Expect::Pin(Pin::default()))
        .run::<TestGame>();
    assert_eq!(continued.pins[0].world, direct.pins.last().unwrap().world);
    assert_eq!(
        continued.pins[0].emitted,
        direct.pins.last().unwrap().emitted
    );
}

#[test]
fn capsule_message_pointer_and_release_starts_run() {
    let identity = Identity::default();
    let mut sim = Sim::new::<TestGame>(
        Args {
            rollback_cues: true,
        },
        7,
        identity,
    )
    .unwrap();
    let mut recorder = exact_game_replay::Recorder::start(&sim, 1).unwrap();
    for _ in 0..3 {
        sim.step(1);
        recorder.observe(&sim).unwrap();
    }
    let start = Start::capsule(&recorder.finish().unwrap(), 2, identity)
        .view(ViewStart::new(3, 100.0, 100.0, 1.0))
        .player(PlayerStart::new(Player(0), &["right"]));
    let report = Scenario::new("capsule inputs", start)
        .renderer(renderer)
        .step(Step::Message {
            player: Player(0),
            topic: "hello".into(),
            payload: data::encode(&()),
        })
        .expect(Expect::Message {
            topic: "reply".into(),
            count: 1,
            range: JournalRange::SinceLastStep,
        })
        .expect(Expect::Cue {
            kind: "roar".into(),
            source: Some(entity()),
            count: 1,
            range: JournalRange::SinceLastStep,
        })
        .step(Step::Pointer {
            player: Player(0),
            view: 3,
            phase: PointerPhase::Down,
            point: [1.0, 4.0],
        })
        .step(Step::Release {
            player: Player(0),
            action: "right".into(),
        })
        .run::<TestGame>();
    report.assert();
    assert_eq!(report.stopped_at, Tick(5));
}

#[test]
fn seeded_stale_stopping_save_is_refused() {
    let report = Scenario::new("failure save", base_start(Args::default()))
        .step(Step::Advance(2))
        .expect(Expect::World(Condition::new("boss dead", boss_dead)))
        .run::<TestGame>();
    let sim = Sim::load::<TestGame>(&report.stopping_save).unwrap();
    assert_eq!(sim.tick(), report.stopped_at);
    assert_eq!(sim.world().require::<State>(entity()).health, 200);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_unreadable_report_is_refused_by_goldens() {
    let passing = passing().run::<TestGame>().to_string();
    assert_eq!(
        normalize_save(&passing),
        include_str!("golden/passing.txt").trim()
    );
    let failing = Scenario::new("one failure", base_start(Args::default()))
        .expect(Expect::World(Condition::new("boss dead", boss_dead)))
        .run::<TestGame>()
        .to_string();
    assert_eq!(
        normalize_save(&failing),
        include_str!("golden/failing.txt").trim()
    );
}

#[cfg(debug_assertions)]
fn normalize_save(text: &str) -> String {
    let head = text.rsplit_once("; save ").unwrap().0;
    format!("{head}; save <bytes>")
}
