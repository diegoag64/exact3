//! Edges: blends whose order, ties and steps matter, numbers at their limits, a run
//! changed through its operations, saved references, and the spring and the retarget
//! at their edges.

mod common;

use common::{id, playing, Rng, Seeded};
use exact_game_clips::{
    Blending, Clip, ClipId, Key, Kind, Library, Mode, Playing, Retarget, Space, SpaceId, Spring,
    ONE,
};
use exact_game_core::math::{acos, cos, Quat, Vec2, Vec3};
use exact_game_core::{Curve, Tick, Track};

// ---- Blends ----

fn turn(degrees: f32) -> Quat {
    Quat::from_axis_angle(Vec3::Z, degrees * core::f32::consts::PI / 180.0)
}

/// The turn between two rotations, in degrees.
fn apart(a: Quat, b: Quat) -> f32 {
    2.0 * acos(a.dot(b).abs().min(1.0)) * 180.0 / core::f32::consts::PI
}

/// A clip of one constant channel.
fn constant(name: &str, kind: Kind, key: Key) -> Clip {
    let clip = Clip::build(name, 10).channel("c", kind, vec![key]);
    clip.finish().unwrap()
}

/// Three constant rotations about one axis, at 0°, +170° and −170° (or the same
/// rotations by their other quaternions), on a triangle.
fn three_turns(negated: [bool; 3], seeded: Seeded) -> Library {
    let names = ["a", "b", "c"];
    let clips = [0.0, 170.0, -170.0]
        .iter()
        .zip(negated)
        .zip(names)
        .map(|((d, neg), name)| {
            let q = turn(*d);
            let q = if neg {
                Quat {
                    x: -q.x,
                    y: -q.y,
                    z: -q.z,
                    w: -q.w,
                }
            } else {
                q
            };
            constant(name, Kind::Rotation, Key::linear(0, q))
        });
    let points = [
        ([0.0, 0.0], id("a")),
        ([1.0, 0.0], id("b")),
        ([0.0, 1.0], id("c")),
    ];
    let space = Space::plane("turns", &points, &[[0, 1, 2]]);
    common::seeded(Library::new(clips.collect(), vec![space]).unwrap(), seeded)
}

fn blended(library: &Library, param: [f32; 2]) -> Quat {
    let blending = Blending::new(SpaceId::of("turns"), param);
    blending.sample(library, 0.0).get::<Quat>("c").unwrap()
}

/// A blend of rotations does not depend on which clip is first: weights
/// (0.002, 0.499, 0.499) and (0, 0.5, 0.5) blend to 180°; a sweep of the first weight
/// from 0.02 to zero and of the other two across each other moves the mean by at most
/// a degree a step; and the mean is the same bits with any rotation's sign flipped.
fn check_rotation_mean(seeded: Seeded) -> Result<(), String> {
    let library = three_turns([false; 3], seeded);
    for param in [[0.499, 0.499], [0.5, 0.5]] {
        let q = blended(&library, param);
        let off = turn_between(q, turn(180.0));
        ensure!(off < 0.01, "at {param:?}: {off}° from 180°");
    }
    let sweeps = [
        (0..=200)
            .map(|i| [0.49 + i as f32 * 0.00005; 2])
            .collect::<Vec<_>>(),
        (0..=200)
            .map(|i| [0.489 + i as f32 * 0.0001, 0.509 - i as f32 * 0.0001])
            .collect(),
    ];
    for sweep in sweeps {
        for pair in sweep.windows(2) {
            let (a, b) = (blended(&library, pair[0]), blended(&library, pair[1]));
            let step = apart(a, b);
            ensure!(step < 1.0, "from {:?} to {:?}: {step}°", pair[0], pair[1]);
        }
    }
    for negated in [
        [true, false, false],
        [false, true, false],
        [true, true, true],
    ] {
        let flipped = three_turns(negated, seeded);
        for param in [[0.499, 0.499], [0.2, 0.3], [0.9, 0.05]] {
            let (a, b) = (blended(&library, param), blended(&flipped, param));
            ensure!(a == b, "signs {negated:?} at {param:?}: {a:?}, not {b:?}");
        }
    }
    Ok(())
}

#[test]
fn a_blend_of_rotations_does_not_depend_on_their_order_or_signs() {
    check_rotation_mean(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_blend_of_rotations_on_the_first_clips_side_is_refused() {
    let refused = check_rotation_mean(Seeded::FirstSide).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("from 180°"), "{refused}");
}

/// A one-tick cycle is legal: a blend of a clip one tick long crosses, at the default
/// rate and at three ticks a tick, what a run of it crosses, a lap a tick each.
#[test]
fn a_one_tick_cycle_is_a_lap_a_tick() {
    let clip = Clip::build("one", 1)
        .marker(0, "start")
        .marker(1, "end")
        .finish()
        .unwrap();
    let space = Space::line("one", &[(0.0, clip.id())]);
    let library = Library::new(vec![clip], vec![space]).unwrap();
    for rate in [ONE, 3 * ONE] {
        let mut blending = Blending::new(SpaceId::of("one"), [0.0, 0.0]);
        blending.set_rate(rate);
        let mut run = playing("one", Mode::Loop, rate, 0);
        for tick in 0..5 {
            let (mut by_blend, mut by_run) = (Vec::new(), Vec::new());
            blending.step(&library, &mut by_blend);
            run.step(&library, &mut by_run);
            assert_eq!(by_blend, by_run, "rate {rate:#x}, tick {tick}");
            let laps = by_run.iter().filter(|m| **m == 0).count();
            assert_eq!(laps, (rate / ONE) as usize, "rate {rate:#x}, tick {tick}");
        }
        let _ = blending.sample(&library, 0.5).get::<f32>("x");
    }
}

/// A blend of one clip in a world crosses what a run of it crosses, tick by tick, in
/// every mode: a new blend starts at its start.
#[test]
fn a_blend_of_one_clip_crosses_what_a_run_of_it_crosses_in_a_world() {
    let clip = Clip::build("ten", 10)
        .marker(0, "start")
        .marker(5, "mid")
        .marker(10, "end");
    let clip = clip.finish().unwrap();
    let space = Space::line("ten", &[(0.0, clip.id())]);
    let library = Library::new(vec![clip], vec![space]).unwrap();
    for (mode, rate) in [
        (Mode::Loop, ONE),
        (Mode::PingPong, 3 * ONE),
        (Mode::Once, -ONE),
    ] {
        let mut sim = common::sim(common::Args {
            scene: common::Scene::Empty,
            ..Default::default()
        });
        let phase = if rate < 0 { 10 * ONE as u32 } else { 0 };
        let (run, blend) = sim.edit(|w| {
            w.insert_resource(library.clone());
            let mut blending = Blending::new(SpaceId::of("ten"), [0.0, 0.0]);
            blending.set_rate(rate);
            blending.set_mode(mode);
            blending.seek(if rate < 0 { 1 << 32 } else { 0 });
            let run = w.spawn(playing("ten", mode, rate, phase));
            (run, w.spawn(blending))
        });
        for tick in 0..40 {
            let crossed = sim.edit(|w| exact_game_clips::advance(w));
            let of = |e| {
                crossed
                    .iter()
                    .filter(|c| c.entity == e)
                    .map(|c| c.marker)
                    .collect()
            };
            let (by_run, by_blend): (Vec<u32>, Vec<u32>) = (of(run), of(blend));
            assert_eq!(by_blend, by_run, "{mode:?}, tick {tick}");
            if tick == 0 && rate > 0 {
                assert_eq!(by_blend, [0], "{mode:?}: the first tick crosses the start");
            }
        }
    }
}

/// Two clips at a tie: the frame and the markers are both the first's.
#[test]
fn a_tie_takes_the_first_clip_for_frame_and_markers_alike() {
    let clip = |name: &str, frame: i32| {
        let clip = Clip::build(name, 4).channel("f", Kind::Frame, vec![Key::step(0, frame)]);
        clip.marker(0, name).finish().unwrap()
    };
    let space = Space::line("tie", &[(0.0, id("first")), (1.0, id("second"))]);
    let library = Library::new(vec![clip("second", 2), clip("first", 1)], vec![space]).unwrap();
    let mut blending = Blending::new(SpaceId::of("tie"), [0.5, 0.0]);
    let weights = library.weights(SpaceId::of("tie"), [0.5, 0.0]).unwrap();
    assert_eq!(weights.weights[..2], [0.5, 0.5]);
    assert_eq!(weights.clips[weights.winner()], id("first"));
    let frame = blending.sample(&library, 0.0).get::<i32>("f");
    let mut crossed = Vec::new();
    blending.step(&library, &mut crossed);
    let first = library.clip(id("first"));
    assert_eq!((frame, crossed.len()), (Some(1), 1));
    assert_eq!(first.markers()[crossed[0] as usize].name, "first");
}

/// A channel that steps takes the heaviest clip's value, whatever its kind; a channel
/// one of whose clips does not step is averaged.
fn check_steps(seeded: Seeded) -> Result<(), String> {
    let key = |step: bool, v: [f32; 4]| Key {
        tick: 0,
        value: v,
        interp: if step {
            exact_game_clips::Interp::Step
        } else {
            exact_game_clips::Interp::Linear
        },
    };
    let q = |d: f32| {
        let q = turn(d);
        [q.x, q.y, q.z, q.w]
    };
    let kinds = [
        (Kind::Number, [0.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]),
        (Kind::Vec3, [0.0, 1.0, 2.0, 0.0], [4.0, 5.0, 6.0, 0.0]),
        (Kind::Colour, [1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]),
        (Kind::Rotation, q(0.0), q(90.0)),
    ];
    for (kind, a, b) in kinds {
        for (step_a, step_b) in [(true, true), (true, false)] {
            let clips = vec![
                constant("a", kind, key(step_a, a)),
                constant("b", kind, key(step_b, b)),
            ];
            let space = Space::line("ab", &[(0.0, id("a")), (1.0, id("b"))]);
            let library = Library::new(clips, vec![space]).unwrap();
            let library = common::seeded(library, seeded);
            let s = Blending::new(SpaceId::of("ab"), [0.4, 0.0]);
            let got = match kind {
                Kind::Colour => s.sample(&library, 0.0).get::<[f32; 4]>("c").unwrap(),
                Kind::Number => [
                    s.sample(&library, 0.0).get::<f32>("c").unwrap(),
                    0.0,
                    0.0,
                    0.0,
                ],
                Kind::Vec3 => {
                    let v = s.sample(&library, 0.0).get::<Vec3>("c").unwrap();
                    [v.x, v.y, v.z, 0.0]
                }
                _ => {
                    let v = s.sample(&library, 0.0).get::<Quat>("c").unwrap();
                    [v.x, v.y, v.z, v.w]
                }
            };
            let held = step_a && step_b;
            ensure!(
                (got == a) == held,
                "{kind:?}, stepping {held}, at weights 0.6 and 0.4: {got:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_stepping_channel_takes_the_heaviest_clips_value() {
    check_steps(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_stepping_channel_averaged_is_refused() {
    let refused = check_steps(Seeded::StepAveraged).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("stepping true"), "{refused}");
}

/// Weights are finite or refused: a triangle of coordinates 1e20 weighs finitely
/// everywhere, a parameter that is not finite is refused by name, and a triangle too
/// thin to weigh by is refused at `Library::new`.
#[test]
fn weights_are_finite_or_refused() {
    let clip = Clip::build("a", 10).finish().unwrap();
    let points = [
        ([0.0, 0.0], id("a")),
        ([1e20, 0.0], id("a")),
        ([0.0, 1e20], id("a")),
    ];
    let space = Space::plane("huge", &points, &[[0, 1, 2]]);
    let library = Library::new(vec![clip.clone()], vec![space]).unwrap();
    let huge = SpaceId::of("huge");
    for param in [
        [1e20, 0.0],
        [5e19, 5e19],
        [-3e38, 3e38],
        [0.0, 0.0],
        [1e-30, 0.0],
    ] {
        let w = library.weights(huge, param).unwrap().weights;
        let sum: f32 = w.iter().sum();
        assert!(
            w.iter().all(|w| *w >= 0.0) && (sum - 1.0).abs() < 1e-6,
            "{param:?}: {w:?}"
        );
        let blending = Blending::new(huge, param);
        assert!(blending.sample(&library, 0.0).entries().count() > 0);
    }
    for param in [[f32::NAN, 0.0], [0.0, f32::INFINITY]] {
        let refused = library.weights(huge, param).unwrap_err().0;
        assert!(refused.contains("give it a finite parameter"), "{refused}");
    }
    let thin = [
        ([0.0, 0.0], id("a")),
        ([1.0, 0.0], id("a")),
        ([2.0, 1e-7], id("a")),
    ];
    let space = Space::plane("thin", &thin, &[[0, 1, 2]]);
    let refused = Library::new(vec![clip], vec![space]).err().unwrap().0;
    assert!(
        refused.contains("too thin") && refused.contains("move a point"),
        "{refused}"
    );
}

#[test]
#[should_panic(expected = "give it a finite parameter")]
fn a_blend_with_a_parameter_that_is_not_finite_is_refused_by_advance() {
    let mut sim = common::sim(common::Args {
        scene: common::Scene::Empty,
        ..Default::default()
    });
    sim.edit(|w| w.spawn(Blending::new(SpaceId::of("gait"), [f32::NAN, 0.0])));
    sim.step(1);
}

// ---- Clips ----

/// Finite keys give finite values: a line from −MAX to MAX is zero at its middle, and
/// a cubic whose result could leave `f32` is refused at `finish`, naming its channel
/// and key.
#[test]
fn finite_keys_give_finite_values() {
    let keys = vec![Key::linear(0, -f32::MAX), Key::linear(2, f32::MAX)];
    let clip = Clip::build("a", 2)
        .channel("n", Kind::Number, keys)
        .finish()
        .unwrap();
    for (tick, phase) in [(0, 0.25), (1, 0.0), (1, 0.75), (2, 0.0)] {
        let n = exact_game_clips::sample(&clip, tick, phase)
            .get::<f32>("n")
            .unwrap();
        assert!(n.is_finite(), "at {tick}+{phase}: {n}");
    }
    assert_eq!(
        exact_game_clips::sample(&clip, 1, 0.0).get::<f32>("n"),
        Some(0.0)
    );
    let cubic = |out: f32| {
        let keys = vec![Key::cubic(0, 3e38f32, out, 0.0), Key::linear(4, 3e38f32)];
        Clip::build("a", 4)
            .channel("n", Kind::Number, keys)
            .finish()
    };
    let refused = cubic(1e38).unwrap_err().0;
    assert!(refused.contains("channel `n`, key 0") && refused.contains("past what an `f32`"));
    cubic(0.0).unwrap();
}

/// A rotation cubic that comes within a quarter of zero is refused at `finish`,
/// naming its tangents; both keys at `q` with tangents `−k·q` and `k·q` have a least
/// length of `1 − k/4`.
#[test]
fn a_rotation_cubic_through_zero_is_refused() {
    let q = turn(30.0);
    let times = |k: f32| Quat {
        x: q.x * k,
        y: q.y * k,
        z: q.z * k,
        w: q.w * k,
    };
    let clip = |k: f32| {
        let keys = vec![Key::cubic(0, q, times(-k), times(k)), Key::linear(1, q)];
        Clip::build("a", 1)
            .channel("r", Kind::Rotation, keys)
            .finish()
    };
    for k in [4.0, 3.1] {
        let refused = clip(k).unwrap_err().0;
        assert!(refused.contains("channel `r`, key 0") && refused.contains("leaving with"));
        assert!(refused.contains("below 0.25") && refused.contains("shorten the tangents"));
    }
    let kept = clip(2.9).unwrap();
    let mid = exact_game_clips::sample(&kept, 0, 0.5)
        .get::<Quat>("r")
        .unwrap();
    assert!(apart(mid, q) < 1e-3, "{mid:?}");
}

/// A frame is checked on the integer, before it is rounded.
#[test]
fn a_frame_is_checked_before_it_is_rounded() {
    let frame = |f: i32| {
        let clip = Clip::build("a", 1).channel("f", Kind::Frame, vec![Key::step(0, f)]);
        clip.finish()
    };
    for f in [16_777_217, -16_777_217, i32::MAX, i32::MIN] {
        let refused = frame(f).unwrap_err().0;
        assert!(refused.contains("from -2^24 to 2^24"), "{f}: {refused}");
    }
    for f in [16_777_216, -16_777_216, 0] {
        let clip = frame(f).unwrap();
        assert_eq!(
            exact_game_clips::sample(&clip, 0, 0.0).get::<i32>("f"),
            Some(f)
        );
    }
}

// ---- Runs ----

/// A run is changed through operations that keep it coherent: a finished once run set
/// to loop or turned back goes on from its end without crossing its end again; a seek
/// crosses nothing on the way and the next tick crosses what is there.
fn check_operations(seeded: Seeded) -> Result<(), String> {
    let clip = Clip::build("c", 4)
        .marker(0, "start")
        .marker(2, "mid")
        .marker(4, "end");
    let library = Library::new(vec![clip.finish().unwrap()], vec![]).unwrap();
    let library = common::seeded(library, seeded);
    let tick = |p: &mut Playing| {
        let mut crossed = Vec::new();
        p.step(&library, &mut crossed);
        crossed
    };
    let finished = || {
        let mut p = playing("c", Mode::Once, 2 * ONE, 0);
        let crossed = [tick(&mut p), tick(&mut p)].concat();
        assert!(
            p.done() && crossed == [0, 1, 2],
            "{p:?} crossed {crossed:?}"
        );
        p
    };
    let mut looped = finished();
    looped.set_mode(Mode::Loop);
    ensure!(!looped.done(), "a finished run set to loop is done");
    let crossed = tick(&mut looped);
    ensure!(
        crossed == [0],
        "set to loop at its end, it crosses {crossed:?}, not [0]"
    );
    let mut turned = finished();
    turned.set_rate(-2 * ONE);
    let crossed = tick(&mut turned);
    ensure!(
        crossed.is_empty(),
        "turned back from its end, it crosses {crossed:?}"
    );
    ensure!(
        turned.phase() == 2 * ONE as u32,
        "turned back, at {:#x}",
        turned.phase()
    );
    let crossed = tick(&mut turned);
    ensure!(
        crossed == [1, 0] && turned.done(),
        "then {crossed:?}, {turned:?}"
    );
    let mut sought = finished();
    sought.seek(2 * ONE as u32);
    ensure!(!sought.done(), "a run sought from its end is done");
    let crossed = tick(&mut sought);
    ensure!(
        crossed == [1, 2],
        "after a seek to the middle, it crosses {crossed:?}"
    );
    Ok(())
}

#[test]
fn a_run_is_changed_through_operations_that_keep_it_coherent() {
    check_operations(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_run_that_recrosses_where_it_stood_is_refused() {
    let refused = check_operations(Seeded::Recrosses).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("it crosses"), "{refused}");
}

/// A clip's saved reference does not move when a clip is added: its id is its name's
/// hash, the same in any library and any order, and two names with one id are
/// refused, naming both.
#[test]
fn adding_a_clip_moves_no_saved_reference() {
    let clip = |name: &str| Clip::build(name, 10).finish().unwrap();
    let one = Library::new(vec![clip("walk")], vec![]).unwrap();
    let three = Library::new(vec![clip("idle"), clip("walk"), clip("run")], vec![]).unwrap();
    let again = Library::new(vec![clip("run"), clip("walk"), clip("idle")], vec![]).unwrap();
    assert_eq!(one.id("walk"), Some(ClipId::of("walk")));
    assert_eq!(three.id("walk"), one.id("walk"));
    assert_eq!(three.clip(ClipId::of("walk")).name(), "walk");
    assert_eq!(three.digest(), again.digest());
    // A save names the clip, not its place: a run decoded against a larger library.
    let run = Playing::new(ClipId::of("walk"), Mode::Loop);
    let bytes = exact_game_core::data::encode(&run);
    let back: Playing = exact_game_core::data::decode(&bytes).unwrap();
    assert_eq!(three.clip(back.clip()).name(), "walk");
    // Two names of one id.
    let [a, b] = ONE_ID;
    let refused = Library::new(vec![clip(a), clip(b)], vec![])
        .err()
        .unwrap()
        .0;
    assert!(refused.contains(a) && refused.contains(b), "{refused}");
    assert!(
        refused.contains("have one id") && refused.contains("rename one"),
        "{refused}"
    );
}

// ---- Motion ----

/// The spring's value and velocity, for a check.
fn spring(value: f32, k: f32, c: f32, m: f32) -> Spring {
    Spring {
        value,
        target: 0.0,
        ..Spring::new(0.0, k, c, m)
    }
}

/// The spring at its edges: a mass of 1e-20 decays as `e^(−kt/c)`, as a massless
/// spring does; a stiffness and a mass of 1e-30 oscillate as `cos t`; a stiffness of
/// 1e-12 settles over 1e12 seconds; and a sweep across the critical damping agrees
/// with a fine integration at every step.
#[test]
fn the_spring_is_finite_and_right_at_its_edges() {
    // Strongly over-damped: within km/c² of the massless decay.
    for (k, c, m, hz, ticks) in [
        (1.0f32, 1.0f32, 1e-20f32, 60, [1u64, 60, 600]),
        (
            1e-12,
            1.0,
            1.0,
            1,
            [1_000_000_000_000, 3_000_000_000_000, 30_000_000_000_000],
        ),
    ] {
        let s = spring(1.0, k, c, m);
        for tick in ticks {
            let (x, v) = s.at(Tick(tick), 0.0, hz);
            let t = tick as f64 / hz as f64;
            let want = (-(k as f64) * t / c as f64).exp();
            assert!(
                ((x as f64) - want).abs() <= 1e-6 * want.max(1e-30) + 1e-12,
                "{k} {m} at {tick}: {x}, not {want}"
            );
            let speed = -(k as f64) / c as f64 * want;
            assert!(
                ((v as f64) - speed).abs() <= 1e-5 * speed.abs() + 1e-30,
                "{k} {m} at {tick}: velocity {v}, not {speed}"
            );
        }
    }
    // Undamped at one radian a second, whatever the scale of stiffness and mass.
    let tiny = spring(1.0, 1e-30, 0.0, 1e-30);
    for tick in [1, 2, 3, 10] {
        let (x, _) = tiny.at(Tick(tick), 0.0, 1);
        let want = cos(tick as f32);
        assert!((x - want).abs() < 1e-5, "at {tick}: {x}, not {want}");
    }
    // Across the critical boundary of k = 100, m = 1 (c = 20).
    let offsets = [-1e-2, -1e-4, -1e-7, -1e-9, 0.0, 1e-9, 1e-7, 1e-4, 1e-2];
    for d in offsets {
        let c = 20.0 * (1.0 + d);
        let s = Spring {
            velocity: 3.0,
            ..spring(2.0, 100.0, c as f32, 1.0)
        };
        for tick in [1, 7, 30, 61] {
            let (x, v) = s.at(Tick(tick), 0.0, 60);
            let (rx, rv) = integrated(&s, tick, 60);
            assert!(
                (x as f64 - rx).abs() < 1e-5,
                "c = {c} at {tick}: {x}, not {rx}"
            );
            assert!(
                (v as f64 - rv).abs() < 1e-4,
                "c = {c} at {tick}: velocity {v}, not {rv}"
            );
        }
    }
}

/// The spring's displacement and velocity by a fourth-order integration in `f64`, a
/// hundred steps a tick.
fn integrated(s: &Spring, ticks: u64, hz: u32) -> (f64, f64) {
    let (k, c, m) = (s.stiffness as f64, s.damping as f64, s.mass as f64);
    let (mut x, mut v) = ((s.value - s.target) as f64, s.velocity as f64);
    let dt = 1.0 / (hz as f64 * 100.0);
    let a = |x: f64, v: f64| -(k * x + c * v) / m;
    for _ in 0..ticks * 100 {
        let (k1x, k1v) = (v, a(x, v));
        let (k2x, k2v) = (
            v + 0.5 * dt * k1v,
            a(x + 0.5 * dt * k1x, v + 0.5 * dt * k1v),
        );
        let (k3x, k3v) = (
            v + 0.5 * dt * k2v,
            a(x + 0.5 * dt * k2x, v + 0.5 * dt * k2v),
        );
        let (k4x, k4v) = (v + dt * k3v, a(x + dt * k3x, v + dt * k3v));
        x += dt / 6.0 * (k1x + 2.0 * k2x + 2.0 * k3x + k4x);
        v += dt / 6.0 * (k1v + 2.0 * k2v + 2.0 * k3v + k4v);
    }
    (x, v)
}

/// A spring outside its range is refused by name, saying what to raise or lower.
#[test]
fn a_spring_outside_its_range_is_refused_by_name() {
    let refused = |s: Spring, hz: u32| s.check(hz).unwrap_err().0;
    assert!(refused(spring(1.0, 1.0, 0.0, 1.0), 0).contains("tick rate above zero"));
    assert!(refused(spring(1.0, 0.0, 0.0, 1.0), 60).contains("raise its stiffness"));
    assert!(refused(spring(1.0, 1.0, 0.0, -1.0), 60).contains("raise its mass"));
    assert!(refused(spring(1.0, 1.0, -1.0, 1.0), 60).contains("raise its damping"));
    assert!(refused(spring(f32::NAN, 1.0, 0.0, 1.0), 60).contains("finite numbers"));
    let wild = Spring {
        velocity: 1e30,
        ..spring(0.0, 1e-30, 0.0, 1.0)
    };
    assert!(refused(wild, 60).contains("lower its velocity or its mass, or raise its stiffness"));
    let fast = spring(1e30, 1e30, 0.0, 1e-30);
    assert!(refused(fast, 60).contains("lower its stiffness"));
    spring(1.0, 1.0, 0.0, 1.0).check(60).unwrap();
}

/// Whether a retarget of `track` toward `to` at tick 5 and each phase is continuous
/// and ends on `to`.
fn continuous<T: exact_game_clips::Affine>(track: Track<T>, to: T, wide: fn(T) -> [f32; 4]) {
    for phase in [0.0, 0.25, 0.5] {
        let before = wide(track.at(Tick(5), phase));
        let moved = track.retarget(Tick(5), phase, to, 4).unwrap();
        let after = wide(moved.at(Tick(5), phase));
        let gap = (0..4)
            .map(|i| (before[i] - after[i]).abs())
            .fold(0.0, f32::max);
        assert!(gap < 1e-5, "at phase {phase}: {before:?} to {after:?}");
        assert_eq!(wide(moved.at(Tick(10), 0.0)), wide(to));
    }
}

/// A retarget is exact for an affine value at phases 0, 0.25 and 0.5, and refused for
/// a rotation at a phase past zero and for a duration of zero.
#[test]
fn a_retarget_is_exact_or_refused() {
    fn track<T: exact_game_clips::Affine>(value: T, target: T) -> Track<T> {
        let curve = Curve::EaseInOut;
        Track {
            value,
            target,
            start: Tick(2),
            ticks: 8,
            curve,
        }
    }
    continuous(track(1.0f32, 5.0), -2.0, |v| [v, 0.0, 0.0, 0.0]);
    let (a, b) = (Vec2::new(1.0, 2.0), Vec2::new(-3.0, 4.0));
    continuous(track(a, b), Vec2::ZERO, |v| [v.x, v.y, 0.0, 0.0]);
    let a = Vec3::new(1.0, 2.0, 3.0);
    continuous(track(a, Vec3::X), Vec3::Z, |v| [v.x, v.y, v.z, 0.0]);
    let (a, b) = ([1.0f32, 0.0, 0.0, 1.0], [0.0f32, 1.0, 0.0, 0.5]);
    continuous(track(a, b), [0.0, 0.0, 1.0, 1.0], |v| v);
    let rotation = Track {
        value: Quat::IDENTITY,
        target: turn(90.0),
        start: Tick(0),
        ticks: 4,
        curve: Curve::Linear,
    };
    let refused = rotation
        .retarget(Tick(1), 0.5, turn(-90.0), 4)
        .unwrap_err()
        .0;
    assert!(refused.contains("retarget at phase 0"), "{refused}");
    assert!(refused.contains("`Track::retarget`"), "{refused}");
    // At a whole tick it starts where the rotation is, to the rounding of bringing it
    // back to length one.
    let at_tick = rotation.retarget(Tick(1), 0.0, turn(-90.0), 4).unwrap();
    let gap = apart(at_tick.at(Tick(1), 0.0), rotation.at(Tick(1), 0.0));
    assert!(
        gap < 1e-3,
        "a rotation retargeted at a whole tick turns {gap}°"
    );
    let refused = Track::constant(1.0f32).retarget(Tick(1), 0.0, 2.0, 0);
    assert!(refused.unwrap_err().0.contains("at least one tick"));
    let refused = rotation.retarget(Tick(1), 0.0, turn(-90.0), 0);
    assert!(refused.unwrap_err().0.contains("at least one tick"));
}

// ---- The rotation mean near ties ----

/// A library of constant rotations, two on a line or three on a triangle, in a space
/// named `r`.
fn rotations(qs: &[Quat], seeded: Seeded) -> Library {
    let names = ["r0", "r1", "r2"];
    let clips = qs.iter().zip(names);
    let clips = clips.map(|(q, name)| constant(name, Kind::Rotation, Key::linear(0, *q)));
    let corners = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
    let space = match qs.len() {
        2 => Space::line("r", &[(0.0, id("r0")), (1.0, id("r1"))]),
        _ => {
            let points: Vec<_> = (0..3).map(|i| (corners[i], id(names[i]))).collect();
            Space::plane("r", &points, &[[0, 1, 2]])
        }
    };
    common::seeded(Library::new(clips.collect(), vec![space]).unwrap(), seeded)
}

/// The blend of a library of [`rotations`] at a parameter, and its weights.
fn mean_of(library: &Library, param: [f32; 2]) -> (Quat, Vec<f32>) {
    let blending = Blending::new(SpaceId::of("r"), param);
    let q = blending.sample(library, 0.0).get::<Quat>("c").unwrap();
    let weights = library.weights(SpaceId::of("r"), param).unwrap().weights;
    (q, weights.to_vec())
}

/// The dominant eigenvector of `Σ w·q·qᵀ` computed a second way: the matrix squared
/// sixty times in `f64`, each divided by its trace, then its largest column.
fn dominant(qs: &[Quat], weights: &[f32]) -> Quat {
    let mut m = [[0.0f64; 4]; 4];
    for (q, w) in qs.iter().zip(weights) {
        let q = [q.x, q.y, q.z, q.w].map(f64::from);
        for i in 0..4 {
            for j in 0..4 {
                m[i][j] += f64::from(*w) * q[i] * q[j];
            }
        }
    }
    for _ in 0..60 {
        let mut p = [[0.0f64; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                p[i][j] = (0..4).map(|k| m[i][k] * m[k][j]).sum();
            }
        }
        let trace: f64 = (0..4).map(|i| p[i][i]).sum();
        m = p.map(|row| row.map(|x| x / trace));
    }
    let j = (0..4).fold(0, |j, i| if m[i][i] > m[j][j] { i } else { j });
    let v = m.map(|row| row[j]);
    let n = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let v = v.map(|x| (x / n) as f32);
    Quat {
        x: v[0],
        y: v[1],
        z: v[2],
        w: v[3],
    }
}

/// The turn between two rotations in degrees, from the chord between their nearer
/// quaternions in `f64`: fine near zero, where an `f32` dot is not.
fn turn_between(a: Quat, b: Quat) -> f64 {
    let (a, b) = ([a.x, a.y, a.z, a.w], [b.x, b.y, b.z, b.w]);
    let chord = |sign: f64| {
        let d = (0..4).map(|i| f64::from(a[i]) - sign * f64::from(b[i]));
        d.map(|x| x * x).sum::<f64>().sqrt()
    };
    4.0 * (chord(1.0).min(chord(-1.0)) / 2.0).asin().to_degrees()
}

/// `q` turned by `r` first: `r·q`.
fn after(r: Quat, q: Quat) -> Quat {
    r * q
}

/// A unit quaternion `p` with `p.w = d`, about a fixed axis.
fn at_dot(d: f32) -> Quat {
    let axis = Vec3::new(-2.0, 1.0, 0.5).normalize_or_zero();
    let s = (1.0 - d * d).sqrt();
    Quat {
        x: axis.x * s,
        y: axis.y * s,
        z: axis.z * s,
        w: d,
    }
}

/// Near a tie the mean is the dominant eigenvector, against the same computed a second
/// way and against what turning every rotation by one rotation must give: two
/// rotations whose quaternions are nearly at right angles at weights about equal;
/// three half turns turned together whose two heaviest weights nearly meet; and three
/// rotations whose quaternions are pairwise far from right angles (a dot of −0.3), at
/// weights about equal.
fn check_near_ties(seeded: Seeded) -> Result<(), String> {
    let turned = Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0).normalize_or_zero(), 0.7);
    let mut pairs = vec![(
        "a pair near a half turn apart",
        [
            Quat::IDENTITY,
            Quat {
                x: 0.0,
                y: 0.0,
                z: 0.9999995,
                w: 0.001,
            },
        ],
    )];
    for d in [1e-3, 2e-3, -2e-3, 1e-2] {
        pairs.push(("a pair", [turned, after(turned, at_dot(d))]));
    }
    for (what, qs) in pairs {
        let library = rotations(&qs, seeded);
        for t in [0.5, 0.4999, 0.5001] {
            let (q, weights) = mean_of(&library, [t, 0.0]);
            let want = dominant(&qs, &weights[..2]);
            let off = turn_between(q, want);
            ensure!(
                off < 1e-3,
                "{what} {qs:?} at {weights:?}: {q:?}, {off}° from {want:?}"
            );
        }
    }
    let half = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| Quat::from_axis_angle(a, core::f32::consts::PI));
    let qs = half.map(|q| after(turned, q));
    let library = rotations(&qs, seeded);
    for e in [2e-3, 1e-3, -1e-3] {
        let (q, weights) = mean_of(&library, [0.4, 0.4 - e]);
        let heaviest = if e > 0.0 { 1 } else { 2 };
        for (how, want) in [
            ("turned", qs[heaviest]),
            ("by squaring", dominant(&qs, &weights)),
        ] {
            let off = turn_between(q, want);
            ensure!(
                off < 1e-3,
                "three half turns at {weights:?}: {q:?}, {off}° from {want:?} ({how})"
            );
        }
    }
    // Unit quaternions at a dot of −0.3 pairwise: `(b·cos θ, b·sin θ, 0, a)` at thirds of
    // a turn, with `a² = (2·(−0.3) + 1)/3`.
    let a = (0.4f32 / 3.0).sqrt();
    let b = (1.0 - a * a).sqrt();
    let apart = [0.0f32, 120.0, 240.0].map(|d| {
        let (y, x) = exact_game_core::math::sin_cos(d.to_radians());
        let u = Quat {
            x: b * x,
            y: b * y,
            z: 0.0,
            w: a,
        };
        after(turned, u)
    });
    let library = rotations(&apart, seeded);
    for param in [[0.333, 0.333], [0.335, 0.333], [0.34, 0.33]] {
        let (q, weights) = mean_of(&library, param);
        let want = dominant(&apart, &weights);
        let off = turn_between(q, want);
        ensure!(
            off < 1e-3,
            "three rotations far apart at {weights:?}: {q:?}, {off}° from {want:?}"
        );
    }
    Ok(())
}

#[test]
fn near_a_tie_the_rotation_mean_is_the_dominant_eigenvector() {
    check_near_ties(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_rotation_mean_of_one_sweep_is_refused() {
    let refused = check_near_ties(Seeded::OneSweep).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("° from"), "{refused}");
}

/// At a tie there is no mean, and the heaviest clip's rotation is taken, the first of
/// the heaviest: half turns about x and about y at equal weights, then a weight's last
/// place toward y; three turns a third apart at weights a last place apart; two
/// rotations whose quaternions are within the gap of a right angle.
fn check_ties(seeded: Seeded) -> Result<(), String> {
    let bits = |q: Quat| [q.x, q.y, q.z, q.w].map(f32::to_bits);
    let pi = core::f32::consts::PI;
    let xy = [
        Quat::from_axis_angle(Vec3::X, pi),
        Quat::from_axis_angle(Vec3::Y, pi),
    ];
    let library = rotations(&xy, seeded);
    let toward_y = f32::from_bits(0.5f32.to_bits() + 1);
    for (t, heaviest) in [(0.5, 0), (toward_y, 1), (0.5001, 1), (0.4999, 0)] {
        let (q, weights) = mean_of(&library, [t, 0.0]);
        ensure!(
            bits(q) == bits(xy[heaviest]),
            "half turns about x and y at {weights:?}: {q:?}, not {:?}",
            xy[heaviest]
        );
    }
    // No `f32` parameter weighs three corners alike: the heaviest is by a last place.
    let thirds = [0.0, 120.0, 240.0].map(turn);
    let library = rotations(&thirds, seeded);
    let (q, weights) = mean_of(&library, [1.0 / 3.0, 1.0 / 3.0]);
    let first = (0..3).fold(0, |h, i| if weights[i] > weights[h] { i } else { h });
    ensure!(
        weights.iter().all(|w| (w - 1.0 / 3.0).abs() < 1e-7) && bits(q) == bits(thirds[first]),
        "three turns a third apart at {weights:?}: {q:?}, not {:?}",
        thirds[first]
    );
    let turned = Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0).normalize_or_zero(), 0.7);
    for d in [2e-4, -2e-4] {
        let pair = [turned, after(turned, at_dot(d))];
        let library = rotations(&pair, seeded);
        let (q, weights) = mean_of(&library, [0.5, 0.0]);
        ensure!(
            bits(q) == bits(pair[0]),
            "a pair at {d} apart from a right angle, at {weights:?}: {q:?}, not the first"
        );
    }
    Ok(())
}

#[test]
fn at_a_tie_the_heaviest_rotation_is_taken() {
    check_ties(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_rotation_mean_with_no_tie_is_refused() {
    let refused = check_ties(Seeded::NoTie).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("not"), "{refused}");
}

// ---- The blend's clock ----

/// Where a clip of `length` ticks is in a blend of `parts` (weight, length) after
/// `ticks` ticks at `rate`, looping, in 16.16 fixed point: from the exact rational
/// position. A weight is taken in 2^-32, which holds every weight of at least 2^-9.
fn exact_place(ticks: u64, rate: u64, parts: &[(f32, u32)], length: u32) -> u64 {
    let w = |x: f32| {
        let v = f64::from(x) * 4294967296.0;
        assert!(v.fract() == 0.0, "{x} is not a whole number of 2^-32");
        v as u128
    };
    let sum: u128 = parts.iter().map(|(x, _)| w(*x)).sum();
    let weighted: u128 = parts.iter().map(|(x, l)| w(*x) * *l as u128).sum();
    let end = (length as u128) << 16;
    // The clip's unfolded travel, `n / weighted` in 16.16: on its seam when whole laps.
    let n = ticks as u128 * rate as u128 * sum * length as u128;
    let place = match n > 0 && n.is_multiple_of(weighted * end) {
        true => end,
        false => (n / weighted) % end,
    };
    place as u64
}

/// The blend's clock carries its remainder: one clip twice crosses what a run of it
/// crosses at every tick of 100,000, at parameters 0.014, 0.4 and 0.5; and after
/// 1,000,000 ticks every clip is where the exact rational position puts it, for
/// unequal lengths and for one clip twice.
fn check_clock(seeded: Seeded) -> Result<(), String> {
    let clip = |name: &str, length: u32| {
        let clip = Clip::build(name, length).marker(0, "start");
        let clip = clip.marker(length / 2, "middle").marker(length, "end");
        clip.finish().unwrap()
    };
    let clips = vec![
        clip("one", 1),
        clip("ten", 10),
        clip("twenty", 20),
        clip("thirty", 30),
    ];
    let spaces = vec![
        Space::line("unequal", &[(0.0, id("twenty")), (1.0, id("thirty"))]),
        Space::line("ten twice", &[(0.0, id("ten")), (1.0, id("ten"))]),
        Space::line("one twice", &[(0.0, id("one")), (1.0, id("one"))]),
    ];
    let library = common::seeded(Library::new(clips, spaces).unwrap(), seeded);
    for param in [0.014, 0.4, 0.5] {
        for (space, clip, mode) in [
            ("one twice", "one", Mode::Once),
            ("one twice", "one", Mode::Loop),
            ("ten twice", "ten", Mode::Once),
            ("ten twice", "ten", Mode::Loop),
        ] {
            let mut blending = Blending::new(SpaceId::of(space), [param, 0.0]);
            blending.set_mode(mode);
            let mut run = playing(clip, mode, ONE, 0);
            let (mut by_blend, mut by_run) = (Vec::new(), Vec::new());
            for tick in 0..100_000 {
                blending.step(&library, &mut by_blend);
                run.step(&library, &mut by_run);
                ensure!(
                    by_blend == by_run,
                    "`{space}` at {param}, {mode:?}, tick {tick}: the blend crossed \
                     {by_blend:?}, a run {by_run:?}"
                );
                by_blend.clear();
                by_run.clear();
            }
        }
    }
    for (space, param, rate) in [
        ("unequal", 0.5, ONE),
        ("unequal", 0.3, 3 * ONE / 2),
        ("ten twice", 0.014, ONE),
        ("ten twice", 0.4, ONE),
        ("ten twice", 0.5, ONE),
    ] {
        let at = [param, 0.0];
        let mut blending = Blending::new(SpaceId::of(space), at);
        blending.set_rate(rate);
        let weights = library.weights(SpaceId::of(space), at).unwrap();
        let parts: Vec<_> = (0..3)
            .filter(|i| weights.weights[*i] > 0.0)
            .map(|i| {
                let length = library.clip(weights.clips[i]).length();
                (weights.weights[i], length)
            })
            .collect();
        let mut crossed = Vec::new();
        for _ in 0..1_000_000 {
            blending.step(&library, &mut crossed);
            crossed.clear();
        }
        for (clip, time, _) in blending.sample(&library, 0.0).entries() {
            let got = (time * 65536.0) as u64;
            let want = exact_place(1_000_000, rate as u64, &parts, clip.length());
            ensure!(
                got == want,
                "`{space}` at {param}, rate {rate:#x}, after 1,000,000 ticks: `{}` at \
                 {got:#x}, not {want:#x}",
                clip.name()
            );
        }
    }
    Ok(())
}

#[test]
fn a_blends_clock_carries_its_remainder() {
    check_clock(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_clock_that_drops_its_remainder_is_refused() {
    let refused = check_clock(Seeded::DropsRest).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("the blend crossed"), "{refused}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_cycle_not_divided_by_the_weights_sum_is_refused() {
    let refused = check_clock(Seeded::Unsummed).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("the blend crossed"), "{refused}");
}

// ---- The spring's phase ----

/// The spring's value and velocity at a whole tick, at 60 ticks a second.
fn at_tick(s: &Spring, tick: u64, seeded: Seeded) -> (f32, f32) {
    #[cfg(debug_assertions)]
    let read = s.at_seeded(Tick(tick), 0.0, 60, seeded);
    #[cfg(not(debug_assertions))]
    let read = s.at(Tick(tick), 0.0, 60);
    let _ = seeded;
    read
}

/// An undamped spring from one at rest that turns `turns` times a tick at 60 ticks a
/// second.
fn turning(turns: f64) -> Spring {
    let w = turns * core::f64::consts::TAU * 60.0;
    Spring {
        value: 1.0,
        ..Spring::new(0.0, (w * w) as f32, 0.0, 1.0)
    }
}

/// A spring that would lose its phase is refused, and one that keeps it keeps it at
/// every time: two springs far past 2^28 turns a tick are refused by `check`, naming
/// what to change; a spring of just under 2^28 turns a tick is admitted and one just
/// over is refused; and at three rates over ticks from 2^2 to 2^62, out to 2^89 turns
/// (a count of turns leaves a `u64` at 2^64), the value from the start agrees with the
/// value from a tick before, re-anchored.
fn check_phase(seeded: Seeded) -> Result<(), String> {
    let first = Spring {
        value: 1e-5,
        ..Spring::new(0.0, 1e38, 0.0, 1e-40)
    };
    let second = Spring::new(0.0, 1e20, 0.0, 1e-20);
    for (s, hz) in [(first, 1), (second, 1)] {
        let refused = s.check(hz).map_err(|e| e.0);
        ensure!(
            refused
                .as_ref()
                .is_err_and(|why| why.contains("turns") && why.contains("lower its stiffness")),
            "{s:?} at {hz} ticks a second: {refused:?}"
        );
    }
    let bound = (1u64 << 28) as f64;
    ensure!(
        turning(bound * 0.999).check(60).is_ok(),
        "{:?}",
        turning(bound * 0.999).check(60)
    );
    ensure!(
        turning(bound * 1.001)
            .check(60)
            .is_err_and(|why| why.0.contains("raise its mass")),
        "a spring of more than 2^28 turns a tick is admitted"
    );
    for turns in [0.1, 3.0e-5, bound * 0.5] {
        let s = turning(turns);
        let w = (turns * core::f64::consts::TAU * 60.0) as f32;
        for k in (2..=62).step_by(4) {
            let tick = 1u64 << k;
            let (x, v) = at_tick(&s, tick, seeded);
            let (x0, v0) = at_tick(&s, tick - 1, seeded);
            let anchored = Spring {
                value: x0,
                velocity: v0,
                start: Tick(tick - 1),
                ..s
            };
            let (x1, v1) = at_tick(&anchored, tick, seeded);
            let made = turns * tick as f64;
            ensure!(
                x.is_finite() && v.is_finite() && x.abs() <= 1.0 + 1e-6,
                "{turns} turns a tick at tick 2^{k}: {x}, {v}"
            );
            ensure!(
                (x - x1).abs() < 1e-5 && (v - v1).abs() < 1e-5 * w,
                "{turns} turns a tick at tick 2^{k} ({made:e} turns): {x} and {v} from the \
                 start, {x1} and {v1} from a tick before"
            );
        }
    }
    Ok(())
}

#[test]
fn a_spring_keeps_its_phase_or_is_refused() {
    check_phase(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_spring_whose_turns_saturate_is_refused() {
    let refused = check_phase(Seeded::TurnsSaturate).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("from a tick before"), "{refused}");
}

// ---- A retarget near its end ----

/// A track retargeted with a seed in a development build.
fn retargeted(
    track: &Track<f32>,
    phase: f32,
    target: f32,
    ticks: u32,
    seeded: Seeded,
) -> Result<Track<f32>, String> {
    #[cfg(debug_assertions)]
    let moved = exact_game_clips::retarget_seeded(track, Tick(5), phase, target, ticks, seeded);
    #[cfg(not(debug_assertions))]
    let moved = track.retarget(Tick(5), phase, target, ticks);
    let _ = seeded;
    moved.map_err(|e| e.0)
}

/// A retarget whose inversion would round away is refused, naming an earlier phase or
/// a longer duration: for every curve, a number retargeted over one tick at phases
/// 0.75, 0.99, 0.9999 and 1 is continuous within 2^-12 of its distance to the target,
/// or refused. At 0.75 every curve is kept, and at 1 every curve is refused.
fn check_near_one(seeded: Seeded) -> Result<(), String> {
    let curves = [
        Curve::Linear,
        Curve::EaseIn,
        Curve::EaseOut,
        Curve::EaseInOut,
        Curve::Step,
    ];
    for curve in curves {
        let track = Track {
            value: 1.0f32,
            target: 5.0,
            start: Tick(2),
            ticks: 8,
            curve,
        };
        for phase in [0.75, 0.99, 0.9999, 1.0] {
            let here = track.at(Tick(5), phase);
            match retargeted(&track, phase, -2.0, 1, seeded) {
                Err(why) => {
                    let named = why.contains("an earlier phase") && why.contains("more ticks");
                    ensure!(
                        phase != 0.75 && (named || phase == 1.0),
                        "{curve:?} at phase {phase}: refused, {why}"
                    );
                }
                Ok(moved) => {
                    let jump = (moved.at(Tick(5), phase) - here).abs();
                    let distance = (here + 2.0).abs();
                    ensure!(
                        phase != 1.0 && jump <= distance / 4096.0,
                        "{curve:?} at phase {phase}: kept, and it moves {jump} of {distance}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn a_retarget_whose_inversion_would_round_away_is_refused() {
    check_near_one(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_retarget_kept_near_its_end_is_refused() {
    let refused = check_near_one(Seeded::NearOneKept).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("kept, and it moves"), "{refused}");
}

// ---- Names and ids ----

/// Two names of one 64-bit id, found by [`find_two_names_of_one_id`].
const ONE_ID: [&str; 2] = ["clip-be7b4a22a7740d14", "clip-a530dd7e19b682cf"];

/// The whole 64-bit hash of a name.
fn hash64(name: &str) -> u64 {
    let mut hash = exact_game_core::data::Hasher::new();
    hash.bytes(name.as_bytes());
    hash.finish()
}

/// An id is its name's whole 64-bit hash.
#[test]
fn an_id_is_its_names_whole_hash() {
    for name in ["walk", "run", "gait", ONE_ID[0], ONE_ID[1]] {
        let (clip, space) = (ClipId::of(name).0, SpaceId::of(name).0);
        assert_eq!((clip, space), (hash64(name), hash64(name)), "`{name}`");
    }
}

/// A name that is absent is absent, though a present clip's or space's name has its
/// id; and the two together are refused, naming both.
fn check_absent(seeded: Seeded) -> Result<(), String> {
    let [a, b] = ONE_ID;
    ensure!(
        ClipId::of(a) == ClipId::of(b) && SpaceId::of(a) == SpaceId::of(b),
        "`{a}` and `{b}` no longer have one id: find two that do with \
         `cargo test --release -p exact-game-clips --test edges -- --ignored`"
    );
    let clip = |name: &str| Clip::build(name, 10).finish().unwrap();
    let space = |name: &str| Space::line(name, &[(0.0, ClipId::of(a))]);
    let library = Library::new(vec![clip(a)], vec![space(a)]).unwrap();
    let library = common::seeded(library, seeded);
    ensure!(
        library.id(a) == Some(ClipId::of(a)) && library.space_id(a) == Some(SpaceId::of(a)),
        "`{a}` is present: {:?}, {:?}",
        library.id(a),
        library.space_id(a)
    );
    let (found, space_found) = (library.id(b), library.space_id(b));
    ensure!(
        found.is_none() && space_found.is_none(),
        "`{b}` is absent, and is found as {found:?} and {space_found:?}"
    );
    let refused = Library::new(vec![clip(a), clip(b)], vec![])
        .err()
        .unwrap()
        .0;
    ensure!(
        refused.contains(a) && refused.contains(b) && refused.contains("rename one"),
        "{refused}"
    );
    Ok(())
}

#[test]
fn a_name_that_is_absent_is_absent() {
    check_absent(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_library_that_finds_a_name_by_its_id_alone_is_refused() {
    let refused = check_absent(Seeded::IdAlone).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("is absent, and is found"), "{refused}");
}

/// Finds two names `clip-<16 hex digits>` of one 64-bit id: a search for a repeat of
/// `x → hash(name(x))` by distinguished points, on four threads, about 2^32 hashes.
#[test]
#[ignore = "a search of about two minutes that prints two names of one id"]
fn find_two_names_of_one_id() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    let name = |x: u64| format!("clip-{x:016x}");
    let f = |x: u64| hash64(&name(x));
    let mark = (1u64 << 22) - 1;
    let (seen, done) = (
        Mutex::new(std::collections::BTreeMap::new()),
        AtomicBool::new(false),
    );
    std::thread::scope(|scope| {
        for thread in 0..4u64 {
            let (seen, done) = (&seen, &done);
            scope.spawn(move || {
                let mut rng = Rng(thread);
                while !done.load(Ordering::Relaxed) {
                    let start = rng.next();
                    let (mut x, mut n) = (start, 0u64);
                    while x & mark != 0 && n < 40 << 22 {
                        (x, n) = (f(x), n + 1);
                    }
                    let prior = seen.lock().unwrap().insert(x, (start, n));
                    let Some((other, m)) = prior.filter(|_| x & mark == 0) else {
                        continue;
                    };
                    let (mut a, mut b) = (start, other);
                    (0..n.saturating_sub(m)).for_each(|_| a = f(a));
                    (0..m.saturating_sub(n)).for_each(|_| b = f(b));
                    while a != b && f(a) != f(b) {
                        (a, b) = (f(a), f(b));
                    }
                    if a != b {
                        println!("{} {} {:#018x}", name(a), name(b), f(a));
                        done.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
    });
}
