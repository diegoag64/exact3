//! Acceptance checks 5 and 6 for buffered input reads (`pressed_within` / `consume`)
//! and pause as a declared argument (LLP 1183.000 F5, F8; LLP 1183 D10).

use exact_game_core::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

type Check = Result<(), String>;

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

// Seeded faults and their refusal helper exist only while debug assertions are enabled.
#[cfg(debug_assertions)]
#[track_caller]
fn refused(check: Check, why: &str) {
    let found = check.expect_err("the check passed a seeded failure");
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

#[cfg(debug_assertions)]
fn inject(sim: &mut Sim, fault: Option<InputFault>) {
    if let Some(fault) = fault {
        sim.inject_input_fault(fault);
    }
}

#[cfg(not(debug_assertions))]
fn inject(_sim: &mut Sim, _fault: Option<()>) {}

// Check 5: `pressed_within` and `consume`, across save/load and rollback.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
struct BufferArgs {
    read_at: u64,
    consume_at: u64,
    bad_window_at: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
struct BufferLog {
    saw_window_4: bool,
    saw_window_3: bool,
    saw_window_2: bool,
    saw_after_consume: bool,
    saw_next_tick: bool,
    p1_saw: bool,
}

components! { resources: [BufferLog] }

struct BufferGame;

impl Game for BufferGame {
    type Args = BufferArgs;

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(w: &mut World, _: &BufferArgs) {
        w.insert_resource(BufferLog::default());
    }

    fn tick(w: &mut World, input: &Input, args: &BufferArgs) {
        let now = w.tick().0;
        let p0 = input.player(Player(0));
        let p1 = input.player(Player(1));
        if args.bad_window_at != 0 && now == args.bad_window_at {
            let _ = p0.pressed_within("jump", PlayerInput::MAX_WINDOW + 1);
        }
        if args.consume_at != 0 && now == args.consume_at {
            p0.consume("jump");
        }
        if now == args.read_at {
            let mut log = w.resource_mut::<BufferLog>();
            log.saw_window_4 = p0.pressed_within("jump", 4);
            log.saw_window_3 = p0.pressed_within("jump", 3);
            log.saw_window_2 = p0.pressed_within("jump", 2);
            log.p1_saw = p1.pressed_within("jump", 4);
            p0.consume("jump");
            log.saw_after_consume = p0.pressed_within("jump", 4);
        } else if now == args.read_at + 1 {
            w.resource_mut::<BufferLog>().saw_next_tick = p0.pressed_within("jump", 4);
        }
    }
}

fn press_release_jump(sim: &mut Sim, at: u64) {
    sim.input(InputEvent {
        at: Tick(at),
        player: Player(0),
        kind: InputKind::Pressed("jump".into()),
    })
    .unwrap();
    sim.input(InputEvent {
        at: Tick(at),
        player: Player(0),
        kind: InputKind::Released("jump".into()),
    })
    .unwrap();
}

#[cfg(debug_assertions)]
type FaultArg = Option<InputFault>;
#[cfg(not(debug_assertions))]
type FaultArg = Option<()>;

fn check_pressed_within(fault: FaultArg) -> Check {
    let args = BufferArgs {
        read_at: 13,
        consume_at: 0,
        bad_window_at: 0,
    };
    let mut continuous =
        Sim::new::<BufferGame>(args, 7, Identity::default()).map_err(|e| e.to_string())?;
    inject(&mut continuous, fault);
    continuous.hold_confirmation();
    press_release_jump(&mut continuous, 10);

    // Step to tick 9 (before the press) and take a rollback checkpoint.
    continuous.step(9);
    let before_press = continuous.checkpoint();

    // Step through tick 10 (press happens at 10) to tick 11, save and checkpoint.
    continuous.step(2);
    ensure!(continuous.tick() == Tick(11), "expected tick 11");
    let save_at_11 = continuous.save();
    let after_press = continuous.checkpoint();

    // Step through ticks 11, 12, 13, 14 (reads at 13, verifies consumed at 14).
    continuous.step(4);
    let log = *continuous.world().resource::<BufferLog>();
    ensure!(
        log.saw_window_4,
        "a press at tick 10 was not seen at tick 13 with window 4"
    );
    ensure!(
        log.saw_window_3,
        "a press at tick 10 was not seen at tick 13 with window 3"
    );
    ensure!(
        !log.saw_window_2,
        "a press at tick 10 was seen at tick 13 with window 2"
    );
    ensure!(
        !log.p1_saw,
        "player 0's press leaked to player 1's pressed_within"
    );
    ensure!(
        !log.saw_after_consume,
        "a consumed press was still seen in the same tick"
    );
    ensure!(
        !log.saw_next_tick,
        "a consumed press was seen again on the next tick"
    );

    // Load the save from tick 11 and verify it answers the same at tick 13.
    let mut loaded = Sim::load::<BufferGame>(&save_at_11).map_err(|e| e.to_string())?;
    loaded.step(4);
    let loaded_log = *loaded.world().resource::<BufferLog>();
    ensure!(
        loaded_log == log,
        "a save at 11 and load answered differently at 13: {loaded_log:?} vs {log:?}"
    );
    ensure!(
        loaded.hash() == continuous.hash(),
        "a save at 11 and load diverged in hash from the continuous run"
    );

    // Rollback to tick 11 (after press, before consume at 13) and re-run to 15.
    continuous
        .restore(&after_press)
        .map_err(|e| e.to_string())?;
    continuous.step(4);
    let rolled_after = *continuous.world().resource::<BufferLog>();
    ensure!(
        rolled_after == log,
        "a rollback to tick 11 answered differently at 13: {rolled_after:?} vs {log:?}"
    );

    // Rollback across the press (to tick 9): re-running keeps the queued press at 10
    // and answers identically.
    continuous
        .restore(&before_press)
        .map_err(|e| e.to_string())?;
    continuous.step(6);
    let rolled_across = *continuous.world().resource::<BufferLog>();
    ensure!(
        rolled_across == log,
        "a rollback across the press answered differently at 13: {rolled_across:?} vs {log:?}"
    );

    // Verify a consume at tick 12 prevents seeing the press at tick 13, and rolling back
    // to tick 11 restores the unconsumed press.
    let mut consume_sim = Sim::new::<BufferGame>(
        BufferArgs {
            read_at: 13,
            consume_at: 12,
            bad_window_at: 0,
        },
        7,
        Identity::default(),
    )
    .map_err(|e| e.to_string())?;
    inject(&mut consume_sim, fault);
    consume_sim.hold_confirmation();
    press_release_jump(&mut consume_sim, 10);
    consume_sim.step(11);
    let ckpt_11 = consume_sim.checkpoint();
    consume_sim.step(4);
    ensure!(
        !consume_sim.world().resource::<BufferLog>().saw_window_4,
        "consuming at tick 12 did not suppress pressed_within at tick 13"
    );
    consume_sim.restore(&ckpt_11).map_err(|e| e.to_string())?;
    consume_sim.set_args(BufferArgs {
        read_at: 13,
        consume_at: 0,
        bad_window_at: 0,
    });
    consume_sim.step(4);
    ensure!(
        consume_sim.world().resource::<BufferLog>().saw_window_4,
        "rolling back across consume did not restore the buffered press"
    );

    // Bound refusal: asking for a window past MAX_WINDOW must be refused loudly.
    let mut bad = Sim::new::<BufferGame>(
        BufferArgs {
            read_at: 0,
            consume_at: 0,
            bad_window_at: 1,
        },
        7,
        Identity::default(),
    )
    .map_err(|e| e.to_string())?;
    let panicked = catch_unwind(AssertUnwindSafe(|| bad.step(2))).is_err();
    ensure!(
        panicked,
        "pressed_within past MAX_WINDOW ({}) was not refused",
        PlayerInput::MAX_WINDOW
    );

    Ok(())
}

#[test]
fn pressed_within_buffers_consumes_saves_and_rolls_back() {
    check_pressed_within(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_buffer_outside_saved_state_is_refused() {
    refused(
        check_pressed_within(Some(InputFault::UnsavedPressBuffer)),
        "answered differently at 13",
    );
}

// Check 6: Pause as a declared argument.

#[derive(Clone, Debug, Default, PartialEq, Eq, Data)]
pub struct PauseArgs {
    #[data(owned)]
    label: String,
    level: u32,
    paused: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Data)]
pub struct PauseLog {
    ticks_run: u64,
    hold_held_on_resume: bool,
    hold_released_on_resume: bool,
    jump_pressed_on_resume: bool,
    jump_held_on_resume: bool,
    jump_buffered_on_resume: bool,
    #[data(owned)]
    messages_on_resume: Vec<u32>,
    resume_tick: u64,
}

mod pause_game {
    use super::*;

    components! { resources: [PauseLog] }

    pub struct GameWithPause;

    impl Game for GameWithPause {
        type Args = PauseArgs;

        fn registration() -> Registration {
            Registration::new().list(list()).pause("paused")
        }

        fn setup(w: &mut World, _: &PauseArgs) {
            w.insert_resource(PauseLog::default());
        }

        fn tick(w: &mut World, input: &Input, _: &PauseArgs) {
            let now = w.tick().0;
            let p0 = input.player(Player(0));
            let mut log = w.resource_mut::<PauseLog>();
            log.ticks_run += 1;
            if now == 100 {
                log.resume_tick = now;
                log.hold_held_on_resume = p0.held("hold");
                log.hold_released_on_resume = p0.released("hold");
                log.jump_pressed_on_resume = p0.pressed("jump");
                log.jump_held_on_resume = p0.held("jump");
                log.jump_buffered_on_resume = p0.pressed_within("jump", 4);
                for msg in input.messages() {
                    if msg.topic == "note" {
                        log.messages_on_resume.push(msg.value::<u32>().unwrap());
                    }
                }
            }
        }
    }

    pub struct MissingPauseField;
    impl Game for MissingPauseField {
        type Args = PauseArgs;
        fn registration() -> Registration {
            Registration::new().pause("no_such_field")
        }
        fn setup(_: &mut World, _: &PauseArgs) {}
        fn tick(_: &mut World, _: &Input, _: &PauseArgs) {}
    }

    pub struct NonBoolPauseField;
    impl Game for NonBoolPauseField {
        type Args = PauseArgs;
        fn registration() -> Registration {
            Registration::new().pause("level")
        }
        fn setup(_: &mut World, _: &PauseArgs) {}
        fn tick(_: &mut World, _: &Input, _: &PauseArgs) {}
    }

    pub struct UnitArgsPause;
    impl Game for UnitArgsPause {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().pause("paused")
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

fn check_pause(fault: FaultArg) -> Check {
    // Registration validation against `Args::shape()`.
    let missing =
        Sim::new::<pause_game::MissingPauseField>(PauseArgs::default(), 1, Identity::default());
    ensure!(
        matches!(
            missing,
            Err(SimError::Pause {
                field: "no_such_field",
                ..
            })
        ),
        "a missing pause field was not refused with SimError::Pause"
    );
    let non_bool =
        Sim::new::<pause_game::NonBoolPauseField>(PauseArgs::default(), 1, Identity::default());
    ensure!(
        matches!(non_bool, Err(SimError::Pause { field: "level", .. })),
        "a non-bool pause field was not refused with SimError::Pause"
    );
    let unit_args = Sim::new::<pause_game::UnitArgsPause>((), 1, Identity::default());
    ensure!(
        matches!(
            unit_args,
            Err(SimError::Pause {
                field: "paused",
                ..
            })
        ),
        "a pause field on non-record Args was not refused"
    );

    let mut sim = Sim::new::<pause_game::GameWithPause>(
        PauseArgs {
            label: "stage-1".into(),
            level: 2,
            paused: false,
        },
        99,
        Identity::default(),
    )
    .map_err(|e| e.to_string())?;
    inject(&mut sim, fault);

    // Hold an action starting at tick 95, then run to tick 100.
    sim.input(InputEvent {
        at: Tick(95),
        player: Player(0),
        kind: InputKind::Pressed("hold".into()),
    })
    .map_err(|e| e.to_string())?;
    sim.step(100);
    ensure!(sim.tick() == Tick(100), "expected tick 100 before pause");

    // Pause at tick 100.
    sim.set_args(PauseArgs {
        label: "stage-1".into(),
        level: 2,
        paused: true,
    });
    ensure!(sim.is_paused(), "sim should report paused after set_args");
    let hash_at_100 = sim.hash();
    let settings = Settings::default();

    // 300 calls to `advance` while paused leave tick at 100 and hash unchanged.
    for _ in 0..300 {
        sim.advance(1, &settings);
    }
    sim.step(10);
    ensure!(
        sim.tick() == Tick(100),
        "paused advances moved tick to {:?}",
        sim.tick()
    );
    ensure!(
        sim.hash() == hash_at_100,
        "paused advances changed the world hash"
    );
    ensure!(
        sim.world().resource::<PauseLog>().ticks_run == 100,
        "paused advances ran ticks"
    );

    // During pause: release held key, press another key, send a message.
    sim.input(InputEvent {
        at: Tick(100),
        player: Player(0),
        kind: InputKind::Released("hold".into()),
    })
    .map_err(|e| e.to_string())?;
    sim.input(InputEvent {
        at: Tick(100),
        player: Player(0),
        kind: InputKind::Pressed("jump".into()),
    })
    .map_err(|e| e.to_string())?;
    sim.send("note", 77u32).unwrap();

    // Save during pause and confirm a loaded sim stays paused.
    let paused_save = sim.save();
    let mut loaded_paused =
        Sim::load::<pause_game::GameWithPause>(&paused_save).map_err(|e| e.to_string())?;
    ensure!(
        loaded_paused.is_paused(),
        "a save taken while paused did not load paused"
    );
    loaded_paused.advance(5, &settings);
    ensure!(
        loaded_paused.tick() == Tick(100),
        "a loaded paused sim ticked while paused"
    );

    // Resume and call `advance(1)` once: exactly one tick runs (to tick 101), no backlog.
    sim.set_args(PauseArgs {
        label: "stage-1".into(),
        level: 2,
        paused: false,
    });
    ensure!(!sim.is_paused(), "sim stayed paused after clearing paused");
    sim.advance(1, &settings);
    ensure!(
        sim.tick() == Tick(101),
        "one advance after resume ran to tick {:?} instead of 101 (backlog played)",
        sim.tick()
    );

    let log = sim.world().resource::<PauseLog>().clone();
    ensure!(
        log.ticks_run == 101,
        "expected 101 total ticks run, got {}",
        log.ticks_run
    );
    ensure!(
        !log.hold_held_on_resume && log.hold_released_on_resume,
        "key released during pause was stuck down or not released at tick 101: {log:?}"
    );
    ensure!(
        !log.jump_pressed_on_resume && log.jump_held_on_resume && !log.jump_buffered_on_resume,
        "key pressed during pause was not folded: {log:?}"
    );
    ensure!(
        log.messages_on_resume == [77],
        "message sent during pause did not arrive at tick 101: {:?}",
        log.messages_on_resume
    );

    Ok(())
}

#[test]
fn pause_stops_the_clock_applies_releases_folds_presses_queues_messages_and_skips_backlog() {
    check_pause(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_resume_that_plays_the_backlog_is_refused() {
    refused(
        check_pause(Some(InputFault::PausePlaysBacklog)),
        "instead of 101 (backlog played)",
    );
}
