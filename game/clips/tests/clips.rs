//! Checks 1, 2 and 10: sampling against hand-computed values, markers against a
//! brute definition, and the table of samples' pinned digest.

mod common;

use common::{id, playing, sample_at, table, Rng, Seeded};
use exact_game_clips::{Blending, Clip, Key, Kind, Library, Mode, Playing, Space, ONE};
use exact_game_core::math::{atan2, Quat, Vec2, Vec3};

// ---- 1. Sampling ----

/// A number channel's keys: held before its first key, stepping, along a line, along
/// a cubic with tangents, and held after its last. Scaled by a power of two, the
/// values stay exact.
fn pattern(scale: f32) -> Vec<Key> {
    let s = |v: f32| v * scale;
    let cubic = Key {
        tick: 20,
        value: [s(5.0), 0.0, 0.0, 0.0],
        interp: exact_game_clips::Interp::Cubic {
            out: [s(0.5), 0.0, 0.0, 0.0],
            into: [s(-0.25), 0.0, 0.0, 0.0],
        },
    };
    vec![
        Key::step(2, s(1.0)),
        Key::linear(10, s(3.0)),
        cubic,
        Key::linear(30, s(2.0)),
    ]
}

/// The pattern's value at a tick, by hand: (tick, phase, value).
const EXPECTED: [(u32, f32, f32); 14] = [
    (0, 0.0, 1.0),        // before the first key
    (2, 0.0, 1.0),        // at a key
    (6, 0.0, 1.0),        // held by a step
    (9, 0.5, 1.0),        // held to the next key
    (10, 0.0, 3.0),       // at a key
    (12, 0.5, 3.5),       // along a line
    (15, 0.0, 4.0),       // along a line
    (20, 0.0, 5.0),       // at a key
    (22, 0.5, 5.3515625), // the cubic at a quarter: 27/32·5 + 9/64·10·0.5 + 10/64·2 + 3/64·10·0.25
    (25, 0.0, 4.4375),    // the cubic at a half: 2.5 + 0.625 + 1 + 0.3125
    (30, 0.0, 2.0),       // at the last key
    (35, 0.0, 2.0),       // after it
    (40, 0.0, 2.0),       // at the clip's end
    (55, 0.5, 2.0),       // past the clip's end
];

/// Widens the pattern to a kind of `width` components, component `i` scaled by 2^i.
fn widened(width: usize) -> Vec<Key> {
    let one = pattern(1.0);
    let mut keys = one.clone();
    for (k, key) in keys.iter_mut().enumerate() {
        for i in 0..width {
            let scale = (1 << i) as f32;
            key.value[i] = one[k].value[0] * scale;
            if let exact_game_clips::Interp::Cubic { out, into } = &mut key.interp {
                let exact_game_clips::Interp::Cubic { out: o, into: n } = one[k].interp else {
                    unreachable!()
                };
                out[i] = o[0] * scale;
                into[i] = n[0] * scale;
            }
        }
    }
    keys
}

/// A rotation's angle about z, in degrees.
fn degrees(q: Quat) -> f64 {
    let x = q.rotate(Vec3::X);
    atan2(x.y, x.x) as f64 * 180.0 / std::f64::consts::PI
}

/// The cubic of a quaternion's components with tangents, brought to length one, by
/// the formula written out in `f64`.
fn hermite_degrees(a: [f64; 4], out: [f64; 4], b: [f64; 4], into: [f64; 4], d: f64, s: f64) -> f64 {
    let (s2, s3) = (s * s, s * s * s);
    let h = [
        2.0 * s3 - 3.0 * s2 + 1.0,
        s3 - 2.0 * s2 + s,
        -2.0 * s3 + 3.0 * s2,
        s3 - s2,
    ];
    let v: Vec<f64> = (0..4)
        .map(|i| h[0] * a[i] + h[1] * d * out[i] + h[2] * b[i] + h[3] * d * into[i])
        .collect();
    let n = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let (z, w) = (v[2] / n, v[3] / n);
    2.0 * z.atan2(w) * 180.0 / std::f64::consts::PI
}

fn check_sampling(seeded: Seeded) -> Result<(), String> {
    let quarter = Quat::from_axis_angle(Vec3::Z, core::f32::consts::FRAC_PI_2);
    let three_quarters = Quat::from_axis_angle(Vec3::Z, 3.0 * core::f32::consts::FRAC_PI_2);
    let tangent = Quat {
        x: 0.0,
        y: 0.0,
        z: 0.1,
        w: 0.0,
    };
    let zero = Quat {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 0.0,
    };
    let clip = Clip::build("every kind", 40)
        .channel("number", Kind::Number, widened(1))
        .channel("vec2", Kind::Vec2, widened(2))
        .channel("vec3", Kind::Vec3, widened(3))
        .channel("colour", Kind::Colour, widened(4))
        .channel(
            "frame",
            Kind::Frame,
            vec![Key::step(2, 0), Key::step(10, 1), Key::step(20, 2)],
        )
        .channel(
            "step",
            Kind::Rotation,
            vec![Key::step(0, Quat::IDENTITY), Key::step(10, quarter)],
        )
        .channel(
            "line",
            Kind::Rotation,
            vec![Key::linear(0, Quat::IDENTITY), Key::linear(10, quarter)],
        )
        .channel(
            "short",
            Kind::Rotation,
            vec![
                Key::linear(0, Quat::IDENTITY),
                Key::linear(10, three_quarters),
            ],
        )
        .channel(
            "cubic",
            Kind::Rotation,
            vec![
                Key::cubic(0, Quat::IDENTITY, tangent, zero),
                Key::linear(10, quarter),
            ],
        )
        .finish()
        .map_err(|e| e.to_string())?;
    let at = |tick, phase| sample_at(&clip, tick, phase, seeded);
    for (tick, phase, want) in EXPECTED {
        let s = at(tick, phase);
        let number = s.get::<f32>("number").unwrap();
        ensure!(
            number == want,
            "number at {tick}+{phase}: {number}, not {want}"
        );
        let v2 = s.get::<Vec2>("vec2").unwrap();
        ensure!(
            v2 == Vec2::new(want, 2.0 * want),
            "vec2 at {tick}+{phase}: {v2:?}"
        );
        let v3 = s.get::<Vec3>("vec3").unwrap();
        let w3 = Vec3::new(want, 2.0 * want, 4.0 * want);
        ensure!(v3 == w3, "vec3 at {tick}+{phase}: {v3:?}, not {w3:?}");
        let c = s.get::<[f32; 4]>("colour").unwrap();
        let wc = [want, 2.0 * want, 4.0 * want, 8.0 * want];
        ensure!(c == wc, "colour at {tick}+{phase}: {c:?}, not {wc:?}");
    }
    let frames = [
        (0, 0),
        (2, 0),
        (9, 0),
        (10, 1),
        (19, 1),
        (20, 2),
        (39, 2),
        (60, 2),
    ];
    for (tick, want) in frames {
        let got = at(tick, 0.75).get::<i32>("frame").unwrap();
        ensure!(got == want, "frame at {tick}.75: {got}, not {want}");
    }
    let rotations: [(&str, u32, f32, f64); 11] = [
        ("step", 0, 0.0, 0.0),
        ("step", 9, 0.5, 0.0),
        ("step", 10, 0.0, 90.0),
        ("step", 30, 0.0, 90.0),
        ("line", 5, 0.0, 45.0),
        ("line", 10, 0.0, 90.0),
        ("line", 20, 0.0, 90.0),
        ("short", 5, 0.0, -45.0), // three quarters of a turn is a quarter the other way
        ("short", 10, 0.0, -90.0),
        ("cubic", 0, 0.0, 0.0),
        ("cubic", 10, 0.0, 90.0),
    ];
    for (channel, tick, phase, want) in rotations {
        let got = degrees(at(tick, phase).get::<Quat>(channel).unwrap());
        ensure!(
            (got - want).abs() < 1e-3,
            "{channel} at {tick}+{phase}: {got}°, not {want}°"
        );
    }
    let q = |q: Quat| [q.x, q.y, q.z, q.w].map(|v| v as f64);
    for (tick, phase) in [(2, 0.5), (5, 0.0), (7, 0.25)] {
        let s = (tick as f64 + phase as f64) / 10.0;
        let want = hermite_degrees(q(Quat::IDENTITY), q(tangent), q(quarter), q(zero), 10.0, s);
        let got = degrees(at(tick, phase).get::<Quat>("cubic").unwrap());
        ensure!(
            (got - want).abs() < 1e-3,
            "cubic rotation at {tick}+{phase}: {got}°, not {want}°"
        );
    }
    Ok(())
}

#[test]
fn sampling_agrees_with_hand_computed_values() {
    check_sampling(Seeded::None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_cubic_that_ignores_its_tangents_is_refused() {
    let refused = check_sampling(Seeded::CubicIgnoresTangents).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("at 22+0.5"), "{refused}");
}

#[test]
fn a_clip_that_cannot_be_read_is_refused_with_its_fix() {
    let refused = |draft: exact_game_clips::Draft| draft.finish().unwrap_err().to_string();
    let e = refused(Clip::build("a", 10).channel("x", Kind::Number, vec![]));
    assert!(e.contains("give it one"), "{e}");
    let keys = vec![Key::linear(5, 1.0f32), Key::linear(5, 2.0f32)];
    let e = refused(Clip::build("a", 10).channel("x", Kind::Number, keys));
    assert!(e.contains("increasing ticks"), "{e}");
    let e = refused(Clip::build("a", 10).channel("f", Kind::Frame, vec![Key::linear(0, 3)]));
    assert!(e.contains("use `Key::step`"), "{e}");
    let e = refused(
        Clip::build("a", 10)
            .channel("x", Kind::Number, vec![Key::step(0, 1.0f32)])
            .root("x"),
    );
    assert!(e.contains("`Vec3`"), "{e}");
    let e = refused(Clip::build("a", 0));
    assert!(e.contains("make it 1 to"), "{e}");
    let e = refused(Clip::build("a", 10).marker(11, "late"));
    assert!(e.contains("past the clip's end"), "{e}");
    let wide = Key::step(0, Vec2::new(1.0, 2.0));
    let e = refused(Clip::build("a", 10).channel("x", Kind::Number, vec![wide]));
    assert!(e.contains("not a finite Number"), "{e}");
    let clip = Clip::build("a", 10).finish().unwrap();
    let twice = Library::new(vec![clip.clone(), clip], vec![])
        .err()
        .unwrap()
        .to_string();
    assert!(twice.contains("rename one"), "{twice}");
}

#[test]
fn a_clip_round_trips_through_its_encoding_and_a_broken_one_is_refused() {
    let library = common::library();
    let bytes = exact_game_core::data::encode(&library);
    let back: Library = exact_game_core::data::decode(&bytes).unwrap();
    assert_eq!(back.digest(), library.digest());
    let clip = library.clip(id("walk"));
    let bytes = exact_game_core::data::encode(clip);
    assert_eq!(
        &exact_game_core::data::decode::<Clip>(&bytes).unwrap(),
        clip
    );
    // The length is the first field after the name: zero is refused.
    let mut broken = bytes.clone();
    let at = 4 + clip.name().len();
    broken[at..at + 4].copy_from_slice(&0u32.to_le_bytes());
    assert!(exact_game_core::data::decode::<Clip>(&broken).is_err());
}

// ---- 2. Markers ----

/// Every crossing of a marker by a run, as (distance travelled, order, marker), in
/// the run's unfolded travel: the clip's position is read along the run's rate, a
/// loop's laps follow each other, and a ping-pong's legs alternate from the one it
/// starts on. A loop's start and end are crossed one after the other at its seam; a
/// ping-pong's turning point is crossed once, as the end of the leg it ends.
fn crossings(clip: &Clip, mode: Mode, ahead: bool, back: bool, limit: u64) -> Vec<(u64, u64, u32)> {
    let end = (clip.length() as u64) << 16;
    // Markers along the rate, in the order a run meets them.
    let mut marks: Vec<(u64, u32)> = clip
        .markers()
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let at = (m.tick as u64) << 16;
            (if ahead { at } else { end - at }, i as u32)
        })
        .collect();
    marks.sort_by_key(|&(q, i)| (q, if ahead { i as i64 } else { -(i as i64) }));
    let mut out = Vec::new();
    let mut order = 0;
    let mut push = |s: u64, i: u32| {
        order += 1;
        out.push((s, order, i));
    };
    match mode {
        Mode::Once => marks.iter().for_each(|&(q, i)| push(q, i)),
        Mode::Loop => {
            for lap in 0..=limit / end + 1 {
                marks.iter().for_each(|&(q, i)| push(lap * end + q, i));
            }
        }
        Mode::PingPong => {
            for leg in 0..=limit / end + 1 {
                let backward = (leg % 2 == 1) != back;
                let mut along: Vec<(u64, u32)> = match backward {
                    true => marks.iter().rev().map(|&(q, i)| (end - q, i)).collect(),
                    false => marks.clone(),
                };
                along.retain(|&(u, _)| leg == 0 || u != 0);
                along.iter().for_each(|&(u, i)| push(leg * end + u, i));
            }
        }
    }
    out.sort();
    out
}

/// Where a run is after travelling to `s` in its unfolded travel: its phase, whether
/// it is coming back, whether it is done.
fn place(clip: &Clip, start: &Playing, s: u64, moved: bool) -> (u32, bool, bool) {
    if !moved {
        return (start.phase(), start.back(), start.done());
    }
    let end = (clip.length() as u64) << 16;
    let (x, back, done) = match start.mode() {
        Mode::Once => (s.min(end), false, s >= end),
        Mode::Loop => ((s - 1) % end + 1, false, false),
        Mode::PingPong => {
            let (leg, u) = ((s - 1) / end, (s - 1) % end + 1);
            let backward = leg % 2 == 1;
            (if backward { end - u } else { u }, backward, false)
        }
    };
    let phase = if start.rate() >= 0 { x } else { end - x };
    (phase as u32, back, done)
}

/// A random clip of 1 to 48 ticks with up to six markers, often at its ends, and a
/// random run of it.
fn case(rng: &mut Rng) -> (Clip, Playing) {
    let length = 1 + rng.below(48) as u32;
    let mut draft =
        Clip::build("case", length).channel("x", Kind::Number, vec![Key::step(0, 0.0f32)]);
    for i in 0..rng.below(7) {
        let tick = match rng.below(4) {
            0 => 0,
            1 => length,
            _ => rng.below(length as u64 + 1) as u32,
        };
        draft = draft.marker(tick, &format!("m{i}"));
    }
    let clip = draft.finish().unwrap();
    let end = (length as i64) << 16;
    let rate = match rng.below(8) {
        0 => 0,
        1 => ONE,
        2 => ONE / 2,
        3 => 2 * ONE,
        4 => 1 + rng.below(ONE as u64) as i32,
        5 => end as i32 + rng.below(2) as i32,
        6 => rng.below(3 * end as u64) as i32,
        _ => ONE / 3,
    };
    let rate = if rng.below(3) == 0 { -rate } else { rate };
    let mode = [Mode::Once, Mode::Loop, Mode::PingPong][rng.below(3) as usize];
    let phase = match rng.below(4) {
        0 => 0,
        1 => end as u32,
        _ => rng.below(end as u64 + 1) as u32,
    };
    (clip, playing("case", mode, rate, phase))
}

/// A blend of one clip, or of it twice, standing where a run of it stands: at the
/// least fraction at which the clip is at the run's phase along its rate.
fn blend_of(clip: &Clip, start: &Playing, twice: bool) -> (Library, Blending) {
    let points = match twice {
        true => vec![(0.0, clip.id()), (1.0, clip.id())],
        false => vec![(0.0, clip.id())],
    };
    let space = Space::line("blend", &points);
    let library = Library::new(vec![clip.clone()], vec![space]).unwrap();
    let mut blending = Blending::new(exact_game_clips::SpaceId::of("blend"), [0.5, 0.0]);
    let (phase, end) = (
        (start.phase() as u64) << 32,
        clip.length() as u64 * ONE as u64,
    );
    blending.seek(match start.rate() >= 0 {
        true => phase.div_ceil(end),
        false => phase / end,
    });
    blending.set_rate(start.rate());
    blending.set_mode(start.mode());
    (library, blending)
}

fn check_markers(seeded: Seeded, cases: u32) -> Result<(), String> {
    let mut rng = Rng(0x5eed);
    let (mut fired, mut several, mut seams) = (0u64, 0u64, 0u64);
    for n in 0..cases {
        let (clip, start) = case(&mut rng);
        let ticks = 1 + rng.below(40);
        let library = Library::new(vec![clip.clone()], vec![]).unwrap();
        let library = common::seeded(library, seeded);
        let (one, mut blend) = blend_of(&clip, &start, false);
        let (two, mut twice) = blend_of(&clip, &start, true);
        let (one, two) = (common::seeded(one, seeded), common::seeded(two, seeded));
        let end = (clip.length() as u64) << 16;
        let ahead = start.rate() >= 0;
        let speed = start.rate().unsigned_abs() as u64;
        let s0 = match ahead {
            true => start.phase() as u64,
            false => end - start.phase() as u64,
        };
        let all = crossings(&clip, start.mode(), ahead, false, s0 + ticks * speed + end);
        let mut run = start;
        let mut finished = false;
        for t in 1..=ticks {
            let (a, b) = (s0 + (t - 1) * speed, s0 + t * speed);
            let want: Vec<u32> = match start.mode() {
                _ if speed == 0 || finished => Vec::new(),
                Mode::Once if b >= end => {
                    finished = true;
                    all.iter()
                        .filter(|e| e.0 >= a && e.0 <= end)
                        .map(|e| e.2)
                        .collect()
                }
                _ => all
                    .iter()
                    .filter(|e| e.0 >= a && e.0 < b)
                    .map(|e| e.2)
                    .collect(),
            };
            let mut got = Vec::new();
            run.step(&library, &mut got);
            let why = || {
                format!(
                    "case {n} ({start:?}, markers {:?}, length {}), tick {t}",
                    clip.markers(),
                    clip.length()
                )
            };
            ensure!(got == want, "{}: crossed {got:?}, not {want:?}", why());
            for (library, blending, what) in
                [(&one, &mut blend, "once"), (&two, &mut twice, "twice")]
            {
                let mut by_blend = Vec::new();
                blending.step(library, &mut by_blend);
                ensure!(
                    by_blend == want,
                    "{}: a blend of the clip {what} crossed {by_blend:?}, not {want:?}",
                    why()
                );
                let sampled = blending.sample(library, 0.0);
                let (_, time, _) = sampled.entries().next().unwrap();
                ensure!(
                    time * ONE as f32 == run.phase() as f32,
                    "{}: a blend of the clip {what} is at {time}, not {}",
                    why(),
                    run.phase() as f32 / ONE as f32
                );
            }
            let (phase, back, done) = place(&clip, &start, b, speed > 0);
            let state = (run.phase(), run.back(), run.done());
            ensure!(
                state == (phase, back, done),
                "{}: at {state:?}, not {:?}",
                why(),
                (phase, back, done)
            );
            fired += got.len() as u64;
            several += (got.len() > 1) as u64;
            seams += (start.mode() == Mode::Loop && a / end != b / end && !got.is_empty()) as u64;
        }
    }
    // The cases reach what the check claims: markers fire, several in a tick, and
    // at a loop's seam.
    ensure!(
        fired > 10_000 && several > 1_000 && seams > 1_000,
        "{fired} {several} {seams}"
    );
    Ok(())
}

#[test]
fn markers_fire_once_each_in_travel_order_over_random_clips() {
    check_markers(Seeded::None, 10_000).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_marker_fired_twice_at_a_loop_seam_is_refused() {
    let refused = check_markers(Seeded::SeamTwice, 10_000).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("crossed"), "{refused}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_blend_that_starts_on_its_seam_is_refused() {
    let refused = check_markers(Seeded::StartOnSeam, 10_000).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("a blend of the clip"), "{refused}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_blend_whose_winner_is_every_entry_of_its_clip_is_refused() {
    let refused = check_markers(Seeded::EveryWinner, 10_000).unwrap_err();
    println!("refused: {refused}");
    assert!(refused.contains("a blend of the clip twice"), "{refused}");
}

#[test]
fn named_cases_cross_as_stated() {
    let clip = Clip::build("c", 10)
        .channel("x", Kind::Number, vec![Key::step(0, 0.0f32)])
        .marker(0, "start")
        .marker(4, "four")
        .marker(10, "end")
        .finish()
        .unwrap();
    let library = Library::new(vec![clip], vec![]).unwrap();
    let run = |playing: Playing, ticks: u32| {
        let mut p = playing;
        (0..ticks)
            .map(|_| {
                let mut got = Vec::new();
                p.step(&library, &mut got);
                got
            })
            .collect::<Vec<_>>()
    };
    let at = |mode, rate| playing("c", mode, rate, 0);
    // A loop at five ticks a tick: the seam's end then start, once each.
    let loops = run(at(Mode::Loop, 5 * ONE), 4);
    assert_eq!(loops, [vec![0, 1], vec![], vec![2, 0, 1], vec![]]);
    // Several in one tick at a high rate: two laps in one tick.
    assert_eq!(run(at(Mode::Loop, 20 * ONE), 1), [vec![0, 1, 2, 0, 1]]);
    // None at rate zero.
    assert_eq!(run(at(Mode::Loop, 0), 3), [vec![], vec![], vec![]]);
    // On the way back, in reverse; the turning point once.
    let pingpong = run(at(Mode::PingPong, 4 * ONE), 6);
    assert_eq!(
        pingpong,
        [vec![0], vec![1], vec![2], vec![], vec![1], vec![0]]
    );
    // Once: the end is reached once, and then nothing.
    assert_eq!(
        run(at(Mode::Once, 6 * ONE), 3),
        [vec![0, 1], vec![2], vec![]]
    );
    // A ping-pong coming back, set to loop, loops.
    let mut back = at(Mode::PingPong, 5 * ONE);
    (0..3).for_each(|_| {
        back.step(&library, &mut Vec::new());
    });
    assert!(back.back(), "{back:?}");
    back.set_mode(Mode::Loop);
    assert_eq!(
        run(back, 4),
        run(playing("c", Mode::Loop, 5 * ONE, 5 * ONE as u32), 4)
    );
}

// ---- 10. Architectures ----

/// The table's digest on this machine. `scripts/three-architectures` compares it
/// with the same table built for wasm32 and run under Bun. It moved because the
/// table now pins 64 public `Curve::ease` values a curve, exact phased retargets,
/// and every start-phase bit at each short and large track boundary.
const PINNED_DIGEST: u64 = 0x44da_2605_ef73_9ee9;

#[test]
fn the_table_of_samples_has_its_pinned_digest() {
    let digest = table::digest();
    assert_eq!(digest, PINNED_DIGEST, "{digest:#018x}");
}
