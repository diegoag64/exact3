//! The native host's checks that need no GPU and no window (items 1, 4, 5, 6, 7,
//! 9 and 10 of its acceptance). Each `seeded_` test is a failure a check refuses.
mod common;

use common::*;
use exact_game_core::{Identity, PointerPhase, Settings, Sim, Size, View, ViewId};
use exact_game_native::{
    held, Clock, Event, Host, Next, Note, Renderer, Seed, Side, Start, World, VIEW,
};
use exact_gpu_device::{Capabilities, Handle, PresentTarget, SurfaceId};
use std::sync::mpsc;
use std::time::Duration;

type Check = Result<(), String>;

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

fn refused(check: Check, why: &str) {
    let error = check.expect_err("the seeded failure was not refused");
    assert!(error.contains(why), "refused for another reason: {error}");
}

// 1. The same world as every other host.

const DRAWS: [(u64, f32); 3] = [(1, 0.5), (20, 0.25), (41, 0.75)];

/// The frames a hostless renderer draws for the fixture's held drive, and its hash.
fn reference(ticks: u64) -> (Vec<(u64, f32, u64)>, u64) {
    let mut sim = Sim::new::<Drift>(
        DriftArgs::default(),
        exact_game_drift::SEED,
        Identity::default(),
    )
    .unwrap();
    let mut renderer = Renderer::new(Capabilities::default(), 1, 0);
    drift_producers(&mut renderer);
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 544.0,
            height: 544.0,
        },
        1.0,
    );
    let target = PresentTarget::Surface {
        surface: SurfaceId(0),
        texture: Handle::new(0, 1),
    };
    let settings = Settings::default();
    renderer.advance(&mut sim, &mut [&mut view], 0, &settings);
    let mut frames = vec![];
    for (at, phase) in DRAWS.into_iter().chain([(ticks, 1.0)]) {
        let n = at - sim.tick().0;
        renderer.advance(&mut sim, &mut [&mut view], n, &settings);
        frames.push((
            at,
            phase,
            held::digest(&renderer.frame(&sim, &view, phase, target.clone())),
        ));
    }
    (frames, sim.hash())
}

fn same_world(seed: Option<Seed>) -> Check {
    let script = scratch("draws.txt");
    let text: String = DRAWS
        .iter()
        .map(|(at, phase)| format!("{at} draw {phase}\n"))
        .collect();
    std::fs::write(&script, text).unwrap();
    let command = exact_game_native::Command {
        input: Some(script),
        seed,
        ..held(60)
    };
    let (_, drawn) = held::run(&drift(DriftArgs::default()), &command)?;
    ensure!(
        format!("{:016x}", drawn.hash) == web_pin(),
        "the world hash {:016x} is not the web's pin {}",
        drawn.hash,
        web_pin()
    );
    let (frames, hash) = reference(60);
    ensure!(hash == drawn.hash, "the hostless renderer's world differs");
    ensure!(
        drawn.frames == frames,
        "the frames' digests differ from a hostless renderer's: {:?} against {frames:?}",
        drawn.frames
    );
    Ok(())
}

#[test]
fn one_the_fixture_is_the_same_world_and_frames_as_a_hostless_renderer() {
    same_world(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_one_a_phase_from_the_wall_clock_is_refused() {
    refused(same_world(Some(Seed::WallPhase)), "digests differ");
}

#[test]
fn one_the_examples_give_the_pinned_hashes() {
    assert_eq!(
        run_example("drift", &["--held", "--ticks", "60", "--hash"]).trim(),
        web_pin()
    );
    let printed = run_example("lantern-field", &["--held", "--ticks", "600", "--hash"]);
    assert_eq!(printed.trim(), format!("{LANTERN_PIN:016x}"));
    let (_, drawn) = held::run(&lantern(), &held(600)).unwrap();
    assert_eq!(drawn.hash, LANTERN_PIN);
}

// 4. The clock.

fn clock(make: &dyn Fn(u32) -> Clock) -> Check {
    let ns = |s: f64| Duration::from_nanos((s * 1e9).round() as u64);
    let irregular = [0.003, 0.025, 1.0 / 60.0, 0.009, 0.040, 0.001];
    for hz in [60u32, 30] {
        for (name, periods) in [
            ("1/60", vec![1.0 / 60.0; 240]),
            ("1/120", vec![1.0 / 120.0; 480]),
            ("irregular", irregular.repeat(40)),
        ] {
            let (mut clock, mut now, mut played) = (make(hz), Duration::ZERO, 0u64);
            clock.due(now);
            for period in periods {
                now += ns(period);
                let (ticks, phase) = clock.due(now);
                played += ticks;
                let exact = now.as_nanos() * u128::from(hz);
                let (due, rest) = (
                    (exact / 1_000_000_000) as u64,
                    (exact % 1_000_000_000) as f64 / 1e9,
                );
                ensure!(
                    played == due,
                    "at {hz} Hz with periods of {name}: {played} ticks by {now:?}, not {due}"
                );
                let close = (phase as f64 - rest).abs() < 1e-6;
                ensure!(
                    close,
                    "at {hz} Hz with periods of {name}: phase {phase} at {now:?}, not {rest}"
                );
                ensure!(
                    (0.0..1.0).contains(&phase),
                    "at {hz} Hz with periods of {name}: phase {phase} is outside 0..1"
                );
            }
            let (ticks, _) = clock.due(now + Duration::from_secs(3));
            ensure!(
                ticks <= 4,
                "at {hz} Hz a 3 s stall plays {ticks} ticks; the cap is 4"
            );
            clock.stop();
            let (ticks, _) = clock.due(now + Duration::from_secs(9));
            ensure!(
                ticks == 0,
                "a stopped clock played {ticks} ticks of the time away"
            );
            let (ticks, _) =
                clock.due(now + Duration::from_secs(9) + ns(1.0 / f64::from(hz) + 1e-9));
            ensure!(
                ticks == 1,
                "after a stop the clock ran {ticks} ticks in one tick's time"
            );
        }
        // A stall from a remainder of 0.3 plays the cap and draws at 0.3, as the
        // web host's clock does; the phase stays below one.
        for owed in [0.0, 0.3, 0.999_999_9] {
            let mut clock = make(hz);
            clock.due(Duration::ZERO);
            let at = ns(owed / f64::from(hz));
            clock.due(at);
            let (ticks, phase) = clock.due(at + Duration::from_secs(3));
            let close = (f64::from(phase) - owed).abs() < 1e-6 && phase < 1.0;
            ensure!(
                ticks == 4 && close,
                "at {hz} Hz a 3 s stall from phase {owed} gives ({ticks}, {phase}), not (4, {owed})"
            );
        }
        // Readings that go back play no time twice: 10 ms forward is no tick.
        let mut clock = make(hz);
        let readings = [1.0, 1.010, 1.0, 1.010];
        let played: u64 = readings.iter().map(|s| clock.due(ns(*s)).0).sum();
        ensure!(
            played == 0,
            "at {hz} Hz readings of {readings:?} s played {played} ticks"
        );
    }
    Ok(())
}

#[test]
fn four_the_clock_runs_what_is_due_caps_a_stall_and_plays_no_time_away() {
    clock(&|hz| Clock::live(hz, 4)).unwrap();
}

#[test]
fn seeded_four_a_clock_that_plays_the_time_away_is_refused() {
    refused(
        clock(&|hz| Clock::live(hz, u64::MAX)),
        "a 3 s stall plays 180 ticks",
    );
}

#[cfg(debug_assertions)]
fn seeded_clock(seed: Seed) -> impl Fn(u32) -> Clock {
    move |hz| {
        let mut clock = Clock::live(hz, 4);
        clock.seed = Some(seed);
        clock
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_four_a_cap_on_the_sum_that_drops_the_fraction_is_refused() {
    refused(
        clock(&seeded_clock(Seed::CapsTheSum)),
        "a 3 s stall from phase 0 gives (4, 1)",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_four_readings_that_go_back_are_refused() {
    refused(clock(&seeded_clock(Seed::ReadsGoBack)), "played 1 ticks");
}

// 5. Rest.

fn world(
    args: DriftArgs,
    scale: f32,
    seed: Option<Seed>,
    count: &Count,
) -> Result<World<Drift>, String> {
    let options = drift(args);
    let mut host = Host::seeded_new(options.start, seed)?;
    host.attach(VIEW, [544.0 / scale, 544.0 / scale], scale)?;
    World::new(host, options.bindings, Box::new(count.clone()))
}

const TICK: Duration = Duration::from_nanos(16_666_667);

/// Turns until the world rests, at most a second of turns.
fn settle(world: &mut World<Drift>, now: &mut Duration) -> Check {
    for _ in 0..60 {
        *now += TICK;
        if world.turn(*now)? == Next::Wait {
            return Ok(());
        }
    }
    Err("the world did not come to rest".into())
}

/// Turns until exactly one more tick has run.
fn one_tick(world: &mut World<Drift>, now: &mut Duration) -> Check {
    let before = world.host.sim().tick().0;
    for _ in 0..5 {
        *now += TICK;
        world.turn(*now)?;
        let ran = world.host.sim().tick().0 - before;
        ensure!(ran <= 1, "{ran} ticks ran in one tick's time");
        if ran == 1 {
            return Ok(());
        }
    }
    Err("no tick ran after an input".into())
}

fn rest(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let mut world = world(
        DriftArgs {
            rest: true,
            ..DriftArgs::default()
        },
        1.0,
        seed,
        &count,
    )?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now).or_else(|e| if seed.is_some() { Ok(()) } else { Err(e) })?;
    let before = count.frames();
    for turn in 0..120 {
        world.apply(Event::Redraw)?;
        now += TICK;
        ensure!(
            world.turn(now)? == Next::Wait,
            "turn {turn} at rest did not wait on events"
        );
    }
    ensure!(
        count.frames() == before,
        "{} frames were submitted at rest",
        count.frames() - before
    );
    world.apply(Event::Key("KeyD".into(), true))?;
    one_tick(&mut world, &mut now)?;
    ensure!(count.frames() > before, "an input did not wake the world");
    Ok(())
}

#[test]
fn five_at_rest_nothing_is_submitted_and_an_input_wakes_the_world() {
    rest(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_five_a_loop_that_always_draws_is_refused() {
    refused(rest(Some(Seed::AlwaysDraws)), "at rest did not wait");
}

#[test]
fn five_the_world_thread_blocks_at_rest_until_an_event_arrives() {
    // In simulated time: 120 redraws at a second, at rest; a key down at two.
    let second = Duration::from_secs(1);
    let mut script: Vec<_> = (0..120).map(|_| (second, Event::Redraw)).collect();
    script.push((2 * second, Event::Key("KeyD".into(), true)));
    let time = Simulated::new(3 * second, script);
    let count = Count {
        now: Some(time.now.clone()),
        ..Count::default()
    };
    let args = DriftArgs {
        rest: true,
        ..DriftArgs::default()
    };
    let (_events, rx) = mpsc::channel();
    let note = world(args, 1.0, None, &count).unwrap().run_by(rx, time);
    let Note::Closed(summary) = note else {
        panic!("the world did not close")
    };
    let at_rest = count.between(second, 2 * second);
    assert_eq!(at_rest, 0, "frames were submitted at rest");
    assert!(
        count.between(2 * second, 3 * second) > 0,
        "an input did not wake the world thread"
    );
    assert!(
        summary.resting > 0 && summary.frames >= 2 && summary.times.is_empty(),
        "{summary:?}"
    );
}

// 6. Input reaches a tick.

fn input(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let mut world = world(
        DriftArgs {
            rest: true,
            ..DriftArgs::default()
        },
        1.0,
        seed,
        &count,
    )?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    let x = first_x(&world.host);
    world.apply(Event::Key("KeyD".into(), true))?;
    one_tick(&mut world, &mut now)?;
    ensure!(
        first_x(&world.host) == x + 0.25,
        "a press did not move the body at the next tick"
    );
    one_tick(&mut world, &mut now)?;
    ensure!(
        first_x(&world.host) == x + 0.5,
        "a held key did not move the body"
    );
    world.apply(Event::Key("KeyD".into(), false))?;
    one_tick(&mut world, &mut now)?;
    ensure!(
        first_x(&world.host) == x + 0.5,
        "a released key still moved the body"
    );
    world.apply(Event::Key("KeyD".into(), true))?;
    one_tick(&mut world, &mut now)?;
    world.apply(Event::Focus(false))?;
    one_tick(&mut world, &mut now)?;
    ensure!(
        first_x(&world.host) == x + 0.75,
        "a focus loss did not release the held key"
    );
    Ok(())
}

#[test]
fn six_a_key_moves_the_fixture_at_the_next_tick_until_released_or_focus_is_lost() {
    input(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_six_an_event_stamped_late_is_refused() {
    refused(
        input(Some(Seed::StampLate)),
        "did not move the body at the next tick",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_six_a_focus_loss_that_keeps_keys_held_is_refused() {
    refused(input(Some(Seed::FocusKeepsHeld)), "did not release");
}

fn pointer(seed: Option<Seed>) -> Check {
    for scale in [1.0f32, 2.0] {
        let count = Count::default();
        let mut world = world(
            DriftArgs {
                rest: true,
                ..DriftArgs::default()
            },
            scale,
            seed,
            &count,
        )?;
        let mut now = Duration::ZERO;
        settle(&mut world, &mut now)?;
        let (x, y) = (200.0 * scale as f64, 100.0 * scale as f64);
        world.apply(Event::Pointer([x, y], PointerPhase::Down))?;
        one_tick(&mut world, &mut now)?;
        let got = world.host.sim().world().resource::<Receipt>().pointer;
        ensure!(
            got == [200 * 64, 100 * 64],
            "at scale {scale} a press at (200, 100) points arrived as {got:?} sixty-fourths"
        );
    }
    Ok(())
}

#[test]
fn six_a_pointer_press_carries_its_position_in_view_units_at_two_scales() {
    pointer(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_six_a_pointer_in_pixels_is_refused() {
    refused(pointer(Some(Seed::PointerInPixels)), "at scale 2");
}

// 7. Resize and scale.

fn resize(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let mut world = world(
        DriftArgs {
            rest: true,
            ..DriftArgs::default()
        },
        1.0,
        seed,
        &count,
    )?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    let before = world.host.report(VIEW, 1.0)?;
    world.apply(Event::Size([1088, 1088], 2.0))?;
    world.turn(now + TICK)?;
    let pixels = world.host.seat(VIEW)?.view.size_pixels();
    ensure!(
        pixels == [1088, 1088],
        "the view is {pixels:?} pixels after a move to scale 2"
    );
    ensure!(
        count.resized.lock().unwrap().last() == Some(&[1088, 1088]),
        "the surface did not follow the view"
    );
    let after = world.host.report(VIEW, 1.0)?;
    ensure!(
        after.seen.len() == before.seen.len(),
        "the view draws other records after a resize"
    );
    for (a, b) in before.seen.iter().zip(&after.seen) {
        let scaled = a
            .placed
            .rect
            .iter()
            .zip(b.placed.rect)
            .all(|(a, b)| (a * 2.0 - b).abs() < 0.01);
        ensure!(
            scaled,
            "a rectangle {:?} became {:?}, not twice its size",
            a.placed.rect,
            b.placed.rect
        );
    }
    world.apply(Event::Size([800, 600], 2.0))?;
    world.turn(now + TICK * 2)?;
    let (size, scale) = (world.host.seat(VIEW)?.size, world.host.seat(VIEW)?.scale);
    ensure!(
        (size.width, size.height, scale) == (400.0, 300.0, 2.0),
        "the view is {size:?} at {scale}"
    );
    ensure!(
        count.resized.lock().unwrap().last() == Some(&[800, 600]),
        "the surface did not follow the view"
    );
    Ok(())
}

#[test]
fn seven_the_view_and_surface_follow_size_and_scale_and_the_report_scales() {
    resize(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_seven_a_resize_that_keeps_the_scale_is_refused() {
    refused(
        resize(Some(Seed::ResizeIgnoresScale)),
        "after a move to scale 2",
    );
}

// 9. A panic in the game.

fn panic(seed: Option<Seed>) -> Check {
    let (events, rx) = mpsc::channel();
    let args = DriftArgs {
        panic_at: 3,
        ..DriftArgs::default()
    };
    let world = world(args, 1.0, seed, &Count::default())?;
    let first = world.run_by(rx, Simulated::new(Duration::from_secs(2), vec![]));
    let mut side = Side::new(events, None, exact_game_native::shared::<()>(), ());
    let Note::Stopped(message) = &first else {
        return Err(format!("the world closed: {first:?}"));
    };
    ensure!(
        message.contains("fixture panic at tick 3"),
        "the note is {message:?}"
    );
    let (title, exit) = side.note(&first);
    ensure!(
        title.is_some_and(|t| t.contains("fixture panic at tick 3")) && !exit,
        "the window was not told once"
    );
    side.forward(Event::Redraw);
    ensure!(
        side.close(),
        "the event side did not answer a close after the world stopped"
    );
    Ok(())
}

#[test]
fn nine_a_panic_in_the_game_stops_the_world_once_and_a_close_is_answered() {
    panic(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_nine_a_world_that_keeps_ticking_after_a_panic_is_refused() {
    refused(panic(Some(Seed::PanicKeepsTicking)), "the world closed");
}

// 10. Save and load across a restart.

const BEFORE: &str = "5 key KeyD down\n12 key KeyD up\n";
const AFTER: &str = "35 key KeyA down\n41 key KeyA up\n";
/// A key and a pointer held across the save and the restart, released after it.
const HELD_BEFORE: &str = "5 key KeyD down\n7 pointer 30 40 down\n";
const HELD_AFTER: &str = "35 key KeyD up\n36 pointer 50 60 up\n";

/// A contact pressed, moved and held across the save; a focus lost after the load
/// cancels it where it last was.
const MOVED_BEFORE: &str = "7 pointer 30 40 down\n9 pointer 50 60 move\n";
const MOVED_AFTER: &str = "35 focus lost\n";
/// A mouse button bound to an action, held across the save.
const BUTTON_BEFORE: &str = "8 button MouseLeft down\n";
const BUTTON_AFTER: &str = "37 button MouseLeft up\n";

fn continues(seed: Option<Seed>) -> Check {
    for (before, after) in [
        (BEFORE, AFTER),
        (HELD_BEFORE, HELD_AFTER),
        (MOVED_BEFORE, MOVED_AFTER),
        (BUTTON_BEFORE, BUTTON_AFTER),
    ] {
        continues_with(seed, before, after, false)?;
    }
    Ok(())
}

/// The fixture with its left mouse button bound to `right`.
fn drift_with_button() -> exact_game_native::Options<Drift> {
    let mut options = drift(DriftArgs::default());
    let bound = options
        .bindings
        .bind_action(exact_game_core::Player(0), "right", "MouseLeft");
    bound.unwrap();
    options
}

/// `forget` is the seed: the resume data beside the save lists nothing held, as a
/// host that keeps no record of what was held would write it.
fn continues_with(seed: Option<Seed>, before: &str, after: &str, forget: bool) -> Check {
    let (first, second, whole, save) = (
        scratch("a.txt"),
        scratch("b.txt"),
        scratch("ab.txt"),
        scratch("30.save"),
    );
    std::fs::write(&first, before).unwrap();
    std::fs::write(&second, after).unwrap();
    std::fs::write(&whole, format!("{before}{after}")).unwrap();
    let options = drift_with_button();
    let script = |path: &std::path::PathBuf| Some(path.clone());
    let command = exact_game_native::Command {
        input: script(&first),
        save: Some(save.clone()),
        seed,
        ..held(30)
    };
    let (world, drawn) = held::run(&options, &command)?;
    held::write(&command, &world, &drawn)?;
    if forget {
        let text = std::fs::read_to_string(held::devices(&save)).unwrap();
        let head = text.lines().next().unwrap().rsplit_once(' ').unwrap().0;
        std::fs::write(held::devices(&save), format!("{head} 0\n")).unwrap();
    }
    for end in [45, 60] {
        let command = exact_game_native::Command {
            input: script(&second),
            load: Some(save.clone()),
            seed,
            ..held(end - 30)
        };
        let (_, resumed) = held::run(&options, &command)?;
        let (_, unbroken) = held::run(
            &options,
            &exact_game_native::Command {
                input: script(&whole),
                ..held(end)
            },
        )?;
        ensure!(
            resumed.hash == unbroken.hash,
            "after {before:?} and a load, tick {end} hashes {:016x}; a run that never stopped hashes {:016x}",
            resumed.hash,
            unbroken.hash
        );
    }
    Ok(())
}

#[test]
fn ten_a_save_loaded_by_another_run_continues_with_an_unbroken_runs_hashes() {
    continues(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_ten_a_load_that_starts_over_is_refused() {
    // Started over at tick 0, the continued run hashes otherwise or finds its
    // script's ticks past its end: either refuses it.
    refused(continues(Some(Seed::LoadStartsOver)), "tick");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_ten_a_load_that_forgets_what_was_held_is_refused() {
    refused(
        continues_with(None, HELD_BEFORE, HELD_AFTER, true),
        "a run that never stopped hashes",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_ten_a_contact_kept_where_it_was_pressed_is_refused() {
    refused(
        continues(Some(Seed::ContactKeepsPress)),
        "a run that never stopped hashes",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_ten_a_load_that_forgets_a_held_button_is_refused() {
    refused(
        continues_with(None, BUTTON_BEFORE, BUTTON_AFTER, true),
        "a run that never stopped hashes",
    );
}

/// Writes a save at `ticks` of `script`; returns the save's path.
fn saved(script: &str, ticks: u64, seed: Option<Seed>) -> Result<std::path::PathBuf, String> {
    let (input, save) = (scratch("r.txt"), scratch("r.save"));
    std::fs::write(&input, script).unwrap();
    let command = exact_game_native::Command {
        input: Some(input),
        save: Some(save.clone()),
        seed,
        ..held(ticks)
    };
    let (world, drawn) = held::run(&drift_with_button(), &command)?;
    held::write(&command, &world, &drawn)?;
    Ok(save)
}

/// A load refuses resume data that is not its save's: missing, empty or cut short
/// where the save had controls held, written for an earlier save at the same
/// path, or another save's.
fn resume_refusals(seed: Option<Seed>) -> Check {
    let load = |save: &std::path::PathBuf| {
        let command = exact_game_native::Command {
            load: Some(save.clone()),
            seed,
            ..held(1)
        };
        held::run(&drift_with_button(), &command).map(|_| ())
    };
    let ours = saved(HELD_BEFORE, 30, seed)?;
    let devices = held::devices(&ours);
    let kept = std::fs::read(&devices).unwrap();
    load(&ours)?;
    let text = String::from_utf8(kept.clone()).unwrap();
    let first = text.lines().next().unwrap_or("").to_string();
    let other = saved(MOVED_BEFORE, 30, seed)?;
    let older = saved(HELD_BEFORE, 29, seed)?;
    let cases: [(&str, Vec<u8>); 4] = [
        ("is empty", vec![]),
        ("lists 0 controls held", format!("{first}\n").into_bytes()),
        ("is stale", std::fs::read(held::devices(&older)).unwrap()),
        (
            "is another save's",
            std::fs::read(held::devices(&other)).unwrap(),
        ),
    ];
    for (why, bytes) in cases {
        std::fs::write(&devices, bytes).unwrap();
        let refusal = load(&ours).err();
        ensure!(
            refusal
                .as_ref()
                .is_some_and(|r| r.contains(why) && r.contains("fix:")),
            "resume data that {why} was not refused so: {refusal:?}"
        );
    }
    std::fs::remove_file(&devices).unwrap();
    ensure!(load(&ours).is_err(), "a save with no resume data loaded");
    Ok(())
}

#[test]
fn ten_a_load_refuses_resume_data_that_is_not_its_saves() {
    resume_refusals(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_ten_resume_data_taken_unchecked_is_refused() {
    refused(
        resume_refusals(Some(Seed::ResumeUnchecked)),
        "was not refused so",
    );
}

#[test]
fn ten_the_example_continues_across_a_process_restart() {
    examples_continue(BEFORE, AFTER);
    examples_continue(HELD_BEFORE, HELD_AFTER);
}

fn examples_continue(before: &str, after: &str) {
    let (first, second, whole, save) = (
        scratch("pa.txt"),
        scratch("pb.txt"),
        scratch("pab.txt"),
        scratch("p30.save"),
    );
    std::fs::write(&first, before).unwrap();
    std::fs::write(&second, after).unwrap();
    std::fs::write(&whole, format!("{before}{after}")).unwrap();
    let path = |p: &std::path::PathBuf| p.to_str().unwrap().to_string();
    run_example(
        "drift",
        &[
            "--held",
            "--ticks",
            "30",
            "--input",
            &path(&first),
            "--save",
            &path(&save),
        ],
    );
    let resumed = run_example(
        "drift",
        &[
            "--held",
            "--ticks",
            "30",
            "--load",
            &path(&save),
            "--input",
            &path(&second),
            "--hash",
        ],
    );
    let unbroken = run_example(
        "drift",
        &[
            "--held",
            "--ticks",
            "60",
            "--input",
            &path(&whole),
            "--hash",
        ],
    );
    assert_eq!(resumed, unbroken);
}

// 3. A start carries the game's identity, its saves carry it, and a load checks it.

fn identity(seed: Option<Seed>) -> Check {
    let ours = Identity {
        logic: 7,
        content: 11,
    };
    let start = |identity| {
        let start = Start::<Drift>::new(identity, DriftArgs::default());
        start
            .seed(exact_game_drift::SEED)
            .producers(drift_producers)
    };
    let mut host = Host::seeded_new(start(ours), seed)?;
    host.advance(3);
    let save = host.sim().save();
    let carried = Sim::inspect(&save).map_err(|e| e.to_string())?.identity;
    ensure!(
        carried == ours,
        "the save carries {carried:?}, not {ours:?}"
    );
    let mut same = Host::seeded_new(start(ours), seed)?;
    same.load(&save)?;
    let other = Identity {
        logic: 7,
        content: 12,
    };
    let mut another = Host::seeded_new(start(other), seed)?;
    let refusal = another.load(&save).err();
    ensure!(
        refusal
            .as_ref()
            .is_some_and(|e| e.contains("fix: load a save this game wrote")),
        "a save of other content loaded: {refusal:?}"
    );
    Ok(())
}

#[test]
fn three_a_start_carries_the_games_identity_and_a_load_checks_it() {
    identity(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_three_a_start_that_drops_the_identity_is_refused() {
    refused(identity(Some(Seed::IdentityDropped)), "the save carries");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_three_a_load_that_ignores_the_identity_is_refused() {
    refused(
        identity(Some(Seed::LoadAnyIdentity)),
        "other content loaded",
    );
}

// 5 (of the fixes). A paused held run ends with a refusal that says how to resume.

fn paused(seed: Option<Seed>) -> Check {
    let command = exact_game_native::Command { seed, ..held(1) };
    let ended = held::run(&lantern_with(true), &command).map(drop);
    let refusal = ended.err().unwrap_or_default();
    ensure!(
        refusal.contains("is paused at tick 0") && refusal.contains("`0 args "),
        "a paused held run asked for a tick ended with {refusal:?}"
    );
    Ok(())
}

#[test]
fn a_paused_held_run_is_refused_with_how_to_resume_it() {
    paused(None).unwrap();
    // The fix the refusal names resumes it.
    let start = held::script("0 args 00").unwrap();
    assert_eq!(start[0].1, held::Line::Args(vec![0]));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_paused_run_that_ends_quietly_is_refused() {
    refused(paused(Some(Seed::PausedEndsQuietly)), "ended with \"\"");
}

// 6 (of the fixes). A size applies before the pointer events that follow it,
// live as held.

fn size_then_pointer(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let rest = DriftArgs {
        rest: true,
        ..DriftArgs::default()
    };
    let mut world = world(rest, 1.0, seed, &count)?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    let start = world.host.sim().tick().0;
    let script = scratch("size-pointer.txt");
    let text = format!("{start} size 544x544 2\n{start} pointer 200 100 down\n");
    std::fs::write(&script, &text).unwrap();
    world.apply(Event::Size([1088, 1088], 2.0))?;
    world.apply(Event::Pointer([200.0, 100.0], PointerPhase::Down))?;
    one_tick(&mut world, &mut now)?;
    let live = world.host.sim().world().resource::<Receipt>().pointer;
    let command = exact_game_native::Command {
        input: Some(script),
        seed,
        ..held(start + 1)
    };
    let (held, _) = held::run(&drift(rest), &command)?;
    let held = held.host.sim().world().resource::<Receipt>().pointer;
    ensure!(
        live == [6400, 3200] && held == live,
        "a press at (200, 100) pixels after a size at scale 2 records {live:?} live and {held:?} held, not [6400, 3200]"
    );
    Ok(())
}

#[test]
fn a_size_applies_before_the_pointer_events_after_it_live_as_held() {
    size_then_pointer(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_pointer_read_before_the_size_is_refused() {
    refused(
        size_then_pointer(Some(Seed::PointerBeforeSize)),
        "records [12800, 6400] live",
    );
}

// 7 (of the fixes). Pointer positions are the web host's to the unit, outside
// the view too.

/// Positions in pixels at a scale, and the sixty-fourths of a point the web host
/// records for them: `Math.round(points * 64)`, a half toward positive infinity.
const POSITIONS: [(f64, [f64; 2], [i32; 2]); 8] = [
    (1.0, [-1.0 / 128.0, -3.0 / 128.0], [0, -1]),
    (1.0, [1.0 / 128.0, 3.0 / 128.0], [1, 2]),
    (1.0, [-1.0, -200.25], [-64, -12816]),
    (1.0, [-5.0 / 128.0, 5.0 / 128.0], [-2, 3]),
    (1.0, [600.0, 10.0 / 64.0], [38400, 10]),
    (2.0, [-1.0 / 64.0, 3.0 / 64.0], [0, 2]),
    (2.0, [-3.0 / 64.0, -2.0], [-1, -64]),
    (2.0, [1200.5, -0.5], [38416, -16]),
];

fn positions(seed: Option<Seed>) -> Check {
    for (scale, [x, y], want) in POSITIONS {
        let count = Count::default();
        let rest = DriftArgs {
            rest: true,
            ..DriftArgs::default()
        };
        let mut world = world(rest, scale as f32, seed, &count)?;
        let mut now = Duration::ZERO;
        settle(&mut world, &mut now)?;
        world.apply(Event::Pointer([x, y], PointerPhase::Down))?;
        one_tick(&mut world, &mut now)?;
        let live = world.host.sim().world().resource::<Receipt>().pointer;
        let script = scratch("position.txt");
        let size = format!("0 size {}x{} {scale}", 544.0 / scale, 544.0 / scale);
        std::fs::write(&script, format!("{size}\n0 pointer {x} {y} down\n")).unwrap();
        let command = exact_game_native::Command {
            input: Some(script),
            seed,
            ..held(1)
        };
        let (held, _) = held::run(&drift(rest), &command)?;
        let held = held.host.sim().world().resource::<Receipt>().pointer;
        ensure!(
            live == want && held == want,
            "at scale {scale} a pointer at ({x}, {y}) pixels records {live:?} live and {held:?} held, not {want:?}"
        );
    }
    Ok(())
}

#[test]
fn pointer_positions_are_the_web_hosts_to_the_unit_outside_the_view_too() {
    positions(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_half_rounded_away_from_zero_is_refused() {
    refused(positions(Some(Seed::PointerRoundsAway)), "not [0, -1]");
}

#[test]
fn the_command_line_and_the_script_refuse_what_they_cannot_read() {
    let parse =
        |args: &[&str]| exact_game_native::Command::parse(args.iter().map(|a| a.to_string()));
    assert!(parse(&["--held", "--ticks", "60", "--size", "400x300", "--scale", "2"]).is_ok());
    assert!(parse(&["--ticks", "60"])
        .unwrap_err()
        .contains("add --held"));
    assert!(parse(&["--bogus"])
        .unwrap_err()
        .contains("is not an option"));
    assert!(parse(&["--size", "400"])
        .unwrap_err()
        .contains("needs a value"));
    assert!(held::script("3 key KeyW sideways")
        .unwrap_err()
        .contains("line 1"));
    assert!(held::script("9 draw 1\n3 draw 1")
        .unwrap_err()
        .contains("order lines by tick"));
    let script = held::script("# a comment\n0 size 200x100 2\n4 pointer 10 20 down # pixels\n5 focus lost\n6 button MouseLeft up").unwrap();
    assert_eq!(script.len(), 4);
    assert_eq!(
        script[0],
        (0, held::Line::Event(Event::Size([400, 200], 2.0)))
    );
}
