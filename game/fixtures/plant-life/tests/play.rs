//! The rules a hand feels, each stated as arithmetic in the test and held to the
//! garden: walking from rest and stopping, the jump, how long a gesture lasts, the
//! time of day a garden opens at, and the bounds a decoded command is held to.

mod support;

use exact_game_core::{InputKind, Player, Tick};
use exact_game_input::{ConnectionId, Device, Hub, RawEvent};
use exact_game_plant_life::*;
use support::*;

/// Ticks a second, and the walk's speed, acceleration and braking.
const H: f64 = 30.0;
const SPEED: f64 = 4.0;
const ACCEL: f64 = 12.0;
const BRAKE: f64 = 20.0;

/// How far a walk from rest goes in `n` ticks held: the velocity after tick `k`
/// is `min(k a / h, v)` and each tick moves by it over `h`. With `m = min(n,
/// floor(v h / a))` ticks of speeding up, that is `a m (m + 1) / 2h² + (n − m) v / h`.
fn held_distance(n: u64) -> f64 {
    let m = n.min((SPEED * H / ACCEL) as u64) as f64;
    ACCEL * m * (m + 1.0) / (2.0 * H * H) + (n as f64 - m) * SPEED / H
}

/// How far a gardener walking at `speed` goes once released: each tick the speed
/// falls by `b / h`, to zero, and the tick moves by what is left.
fn braking_distance(speed: f64) -> f64 {
    let mut v = speed;
    let mut d = 0.0;
    while v > 1e-9 {
        v = (v - BRAKE / H).max(0.0);
        d += v / H;
    }
    d
}

fn speed_after(n: u64) -> f64 {
    (n as f64 * ACCEL / H).min(SPEED)
}

#[test]
fn a_walk_from_rest_speeds_up_and_brakes_as_the_rule_states() {
    for n in [6, 12, 30] {
        let mut g = Garden::new(7);
        g.press("east");
        g.step(n);
        let held = f64::from(g.position().x);
        let expected = held_distance(n);
        assert!(
            (held - expected).abs() < 1e-4,
            "after {n} ticks held from rest the gardener is {held} m east, not {expected}"
        );
        g.release("east");
        g.step(30);
        let stopped = f64::from(g.position().x);
        let expected = held_distance(n) + braking_distance(speed_after(n));
        assert!(
            (stopped - expected).abs() < 1e-4,
            "released after {n} ticks the gardener stops {stopped} m east, not {expected}"
        );
    }
}

#[test]
fn physical_wasd_axes_move_the_gardener_in_their_named_directions() {
    for (code, axis) in [
        ("KeyW", [0.0, 1.0]),
        ("KeyA", [-1.0, 0.0]),
        ("KeyS", [0.0, -1.0]),
        ("KeyD", [1.0, 0.0]),
    ] {
        let mut hub = Hub::new(bindings());
        let keyboard = ConnectionId(1);
        hub.join(keyboard, Device::keyboard("test"), Some(Player(0)), Tick(0))
            .unwrap();
        let [event] = hub
            .raw(
                keyboard,
                RawEvent::Key {
                    code: code.into(),
                    down: true,
                },
                Tick(0),
            )
            .try_into()
            .unwrap();
        assert_eq!(event.kind, InputKind::Axis("move".into(), axis));
        let mut garden = Garden::new(7);
        garden.sim.input(event).unwrap();
        garden.step(1);
        let point = garden.position();
        assert!(
            point.x * axis[0] - point.z * axis[1] > 0.0,
            "{code}: {point:?}"
        );
    }
}

#[test]
fn a_walk_of_a_plot_ends_on_the_next_plot() {
    for plots in 1..=3 {
        let mut g = Garden::new(7);
        g.press("east");
        g.step(play::walk_ticks(plots));
        g.release("east");
        g.step(play::STOP_TICKS);
        let x = f64::from(g.position().x);
        assert!(
            (x - 2.0 * plots as f64).abs() < 0.05,
            "a walk of {plots} plots ends at {x} m"
        );
        assert_eq!(
            hud(&mut g).care.plot.map(|(t, _)| t),
            Some([plots as u16, 0])
        );
    }
}

/// The jump's height and gravity, and the vertical rule: a press on the ground
/// starts the rise at `√(2 g h)`, and each tick in the air moves by `v/h − g/2h²`
/// and slows by `g/h`, which is the parabola `v t − g t²/2` at each tick.
const JUMP: f64 = 1.2;
const GRAVITY: f64 = 9.81;

fn height_after(k: u64) -> f64 {
    let t = k as f64 / H;
    let rise = (2.0 * GRAVITY * JUMP).sqrt();
    (rise * t - GRAVITY * t * t / 2.0).max(0.0)
}

#[test]
fn a_jump_rises_and_lands_on_the_parabola_and_a_load_in_the_air_lands_alike() {
    let mut jumping = false;
    bindings().each(|player, action, controls, _| {
        jumping |=
            player == exact_game_core::Player(0) && action == "jump" && controls == ["Space"];
    });
    assert!(jumping, "Space jumps");
    let mut g = Garden::new(7);
    g.press("jump");
    g.step(1);
    g.release("jump");
    let mut back = None;
    let flight = (2.0 * (2.0 * GRAVITY * JUMP).sqrt() / GRAVITY * H).ceil() as u64;
    for k in 1..=flight + 2 {
        let y = f64::from(g.position().y);
        assert!(
            (y - height_after(k)).abs() < 1e-3,
            "{k} ticks after the press the gardener is {y} m up, not {}",
            height_after(k)
        );
        if k == 10 {
            back = Some(g.reloaded());
            g.press("jump");
        }
        g.step(1);
        if k == 10 {
            g.release("jump");
        }
    }
    assert_eq!(g.position().y, 0.0, "landed on tick {flight}");
    let mut back = back.expect("a garden loaded in the air");
    back.step(flight + 2 - 10);
    assert_eq!(
        back.position(),
        g.position(),
        "a press in the air does nothing"
    );
    assert!(
        gardener_and_seed(&back) == gardener_and_seed(&g),
        "the rise is saved"
    );
}

fn gesture(g: &Garden) -> Gesture {
    let mut found = Gesture::None;
    g.r().query::<&Gardener>().for_each(|d| found = d.gesture);
    found
}

/// A gesture lasts 0.65 s and a harvest 0.8 s; it is over on the first tick at
/// least that long after it began: the twentieth and the twenty-fourth at 30 Hz.
#[test]
fn a_gesture_ends_on_the_first_tick_its_length_has_passed() {
    let mut g = Garden::new(7);
    g.tap("act");
    assert_eq!(gesture(&g), Gesture::Plant);
    let ended = |g: &mut Garden| {
        let mut on = 0;
        while gesture(g) != Gesture::None {
            g.step(1);
            on += 1;
        }
        on
    };
    assert_eq!(ended(&mut g), (0.65f64 * H).ceil() as u64, "planting");
    g.step(s(25));
    g.tap("act");
    assert_eq!(gesture(&g), Gesture::Harvest);
    assert_eq!(ended(&mut g), (0.8f64 * H).ceil() as u64, "harvesting");
}

/// The time of day is `(now + day/12) mod day` over the day: a garden opens a
/// twelfth of the way through it, in the morning.
#[test]
fn a_new_garden_opens_in_the_morning() {
    let day = s(balance::DAY_S);
    let phase = |now: u64| ((now + day / 12) % day) as f32 / day as f32;
    let mut g = Garden::new(5);
    assert_eq!(instance::<Clock>(&mut g).day, phase(0));
    g.step(s(300));
    assert_eq!(instance::<Clock>(&mut g).day, phase(s(300)));
    g.step(day - day / 12 - 1 - s(300));
    assert_eq!(instance::<Clock>(&mut g).day, (day - 1) as f32 / day as f32);
    g.step(1);
    assert_eq!(
        instance::<Clock>(&mut g).day,
        0.0,
        "the next day begins at sunrise"
    );
}

fn clock(g: &Garden) -> GardenClock {
    *g.r().resource::<GardenClock>()
}

#[test]
fn an_away_past_its_limit_is_refused_before_anything_changes() {
    let mut g = Garden::new(9);
    g.tap("act");
    g.send(Command::Away(s(60)));
    for ticks in [u64::MAX, MAX_AWAY + 1] {
        let (digest, before) = (garden_digest(&g), clock(&g));
        g.send(Command::Away(ticks));
        let note = *g.notes.last().unwrap();
        assert_eq!((note.what, note.count), (What::AwayTooLong, MAX_AWAY));
        assert_eq!(clock(&g), before, "the clock does not move");
        assert_eq!(
            garden_digest(&g),
            digest,
            "and nothing in the garden changes"
        );
    }
    g.send(Command::Away(MAX_AWAY));
    assert_eq!(g.last(), What::Away);
    assert_eq!(clock(&g).away, s(60) + MAX_AWAY, "a second span adds");
}

#[exact_game_core::development_only]
#[test]
fn fill_plants_at_most_the_plots_that_remain() {
    let mut g = Garden::new(3);
    g.tap("act");
    g.develop(Development::DevFill(u32::MAX));
    let plots = u32::from(balance::MAX_SIZE).pow(2);
    let note = *g.notes.last().unwrap();
    assert_eq!(
        (note.what, note.count),
        (What::Filled, u64::from(plots - 1))
    );
    assert_eq!(g.census().plants, plots);
    g.develop(Development::DevFill(1));
    assert_eq!(
        g.notes.last().unwrap().count,
        0,
        "a full garden plants nothing"
    );
}

#[test]
fn a_harvest_note_names_the_fruit_picked_and_its_value() {
    let mut g = Garden::new(7);
    g.tap("act");
    g.step(s(20) + 3);
    g.tap("act");
    let note = *g.notes.last().unwrap();
    let (_, item) = g.bag()[0];
    assert_eq!((note.what, note.count), (What::Harvested, 1));
    assert_eq!(note.coins, item.value(), "the note gives the fruit's value");
    let fruit = note.fruit.expect("the note names the fruit");
    assert_eq!(
        (fruit.kind, fruit.muts, fruit.fed),
        (item.kind, item.muts, item.fed)
    );
    assert_eq!(fruit.grams, hud::grams(item.weight));
}
