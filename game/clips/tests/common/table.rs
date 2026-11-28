//! A table of samples over every kind, every interpolation, a crossfade, both blend
//! spaces, rotations blended at and near ties, a blend's clock over many ticks, the
//! spring in its three regimes and far from its start, and a retargeted tween, and its
//! digest: the same on every architecture.

#[allow(dead_code)]
#[path = "../../examples/indexed_run.rs"]
mod indexed_run;

use exact_game_clips::{
    sample, Blending, Clip, ClipId, Fading, Interp, Key, Kind, Library, Mode, Playing, Space,
    SpaceId, Spring, ONE,
};
use exact_game_core::data::Hasher;
use exact_game_core::math::{Quat, Vec2, Vec3};
use exact_game_core::{Curve, Phase, Tick, Track};

/// Keys of every interpolation for a kind: a step, a line and a cubic.
fn keys(kind: Kind) -> Vec<Key> {
    let v = |a: f32| match kind {
        Kind::Rotation => Quat::from_axis_angle(Vec3::new(0.6, 0.0, 0.8), a).normalize(),
        _ => Quat {
            x: a,
            y: -a * 0.5,
            z: a * 0.25,
            w: 1.0 - a,
        },
    };
    let pack = |q: Quat| {
        let width = match kind {
            Kind::Number | Kind::Frame => 1,
            Kind::Vec2 => 2,
            Kind::Vec3 => 3,
            Kind::Rotation | Kind::Colour => 4,
        };
        let mut out = [q.x, q.y, q.z, q.w];
        out[width..].iter_mut().for_each(|x| *x = 0.0);
        out
    };
    let key = |tick, a, interp| Key {
        tick,
        value: pack(v(a)),
        interp,
    };
    if kind == Kind::Frame {
        return (0..4).map(|i| Key::step(i * 7, i as i32 * 3 - 2)).collect();
    }
    let cubic = Interp::Cubic {
        out: pack(v(0.3)),
        into: pack(v(-0.2)),
    };
    vec![
        key(1, 0.1, Interp::Step),
        key(6, 0.9, Interp::Linear),
        key(13, 1.7, cubic),
        key(22, 0.4, Interp::Linear),
    ]
}

const KINDS: [Kind; 6] = [
    Kind::Number,
    Kind::Vec2,
    Kind::Vec3,
    Kind::Rotation,
    Kind::Colour,
    Kind::Frame,
];

fn library() -> Library {
    let mut every = Clip::build("every", 25);
    for (i, kind) in KINDS.iter().enumerate() {
        every = every.channel(&format!("c{i}"), *kind, keys(*kind));
    }
    let root = vec![
        Key::linear(0, Vec3::ZERO),
        Key::linear(25, Vec3::new(2.0, 1.0, 0.0)),
    ];
    let every = every.channel("root", Kind::Vec3, root).root("root");
    let other = Clip::build("other", 23).channel("c0", Kind::Number, keys(Kind::Number));
    let third = Clip::build("third", 31).channel("c3", Kind::Rotation, keys(Kind::Rotation));
    let clips = [every, other, third].map(|d| d.finish().unwrap()).to_vec();
    let id = ClipId::of;
    let line = Space::line(
        "line",
        &[(0.0, id("every")), (1.0, id("other")), (3.0, id("third"))],
    );
    let points = [
        ([0.0, 0.0], id("every")),
        ([2.0, 0.0], id("other")),
        ([0.0, 2.0], id("third")),
    ];
    let plane = Space::plane("plane", &points, &[[0, 1, 2]]);
    Library::new(clips, vec![line, plane]).unwrap()
}

/// Constant rotations, and blend spaces of them at and near ties.
fn ties() -> Library {
    let half = |axis: Vec3| Quat::from_axis_angle(axis, core::f32::consts::PI);
    let turned = Quat::from_axis_angle(Vec3::new(0.6, 0.0, 0.8), 0.7);
    let rotations = [
        ("one", Quat::IDENTITY),
        (
            "near half",
            Quat {
                x: 0.0,
                y: 0.0,
                z: 0.9999995,
                w: 0.001,
            },
        ),
        ("x", turned * half(Vec3::X)),
        ("y", turned * half(Vec3::Y)),
        ("z", turned * half(Vec3::Z)),
    ];
    let clips = rotations.map(|(name, q)| {
        let keys = vec![Key::linear(0, q)];
        Clip::build(name, 10)
            .channel("r", Kind::Rotation, keys)
            .finish()
            .unwrap()
    });
    let id = ClipId::of;
    let pair = Space::line("pair", &[(0.0, id("one")), (1.0, id("near half"))]);
    let xy = Space::line("xy", &[(0.0, id("x")), (1.0, id("y"))]);
    let corners = [
        ([0.0, 0.0], id("x")),
        ([1.0, 0.0], id("y")),
        ([0.0, 1.0], id("z")),
    ];
    let xyz = Space::plane("xyz", &corners, &[[0, 1, 2]]);
    Library::new(clips.to_vec(), vec![pair, xy, xyz]).unwrap()
}

/// What the table holds, as one hash of every value's bits.
pub fn digest() -> u64 {
    let library = library();
    let mut hash = Hasher::new();
    let mut put = |v: [f32; 4]| v.iter().for_each(|x| hash.u64(x.to_bits() as u64));
    let every = library.clip(ClipId::of("every"));
    for tick in 0..28 {
        for phase in [0.0, 0.3] {
            let s = sample(every, tick, phase);
            put([s.get::<f32>("c0").unwrap(), 0.0, 0.0, 0.0]);
            let v2 = s.get::<Vec2>("c1").unwrap();
            put([v2.x, v2.y, 0.0, 0.0]);
            let v3 = s.get::<Vec3>("c2").unwrap();
            put([v3.x, v3.y, v3.z, 0.0]);
            let q = s.get::<Quat>("c3").unwrap();
            put([q.x, q.y, q.z, q.w]);
            put(s.get::<[f32; 4]>("c4").unwrap());
            put([s.get::<i32>("c5").unwrap() as f32, 0.0, 0.0, 0.0]);
        }
    }
    for elapsed in 0..=10 {
        let mut from = Playing::new(ClipId::of("every"), Mode::Loop);
        from.seek(5 * ONE as u32);
        let fading = Fading {
            from,
            elapsed,
            ticks: 10,
            ease: Curve::EaseInOut,
        };
        let to = Playing::new(ClipId::of("other"), Mode::PingPong);
        let s = fading.sample(&library, &to, 0.5);
        put([s.get::<f32>("c0").unwrap(), fading.weights()[0], 0.0, 0.0]);
    }
    for (space, params) in [
        (SpaceId::of("line"), [[-0.5, 0.0], [0.4, 0.0], [2.2, 0.0]]),
        (SpaceId::of("plane"), [[0.5, 0.5], [3.0, -1.0], [0.1, 1.5]]),
    ] {
        for param in params {
            let w = library.weights(space, param).unwrap();
            put([
                w.weights[0],
                w.weights[1],
                w.weights[2],
                w.clips[0].0 as f32,
            ]);
            let mut blending = Blending::new(space, param);
            blending.seek(0x5555_5555);
            let sampled = blending.sample(&library, 0.25);
            let q = sampled.get::<Quat>("c3").unwrap_or(Quat::IDENTITY);
            put([q.x, q.y, q.z, q.w]);
            put([sampled.get::<f32>("c0").unwrap(), 0.0, 0.0, 0.0]);
        }
    }
    let ties = ties();
    for (space, params) in [
        ("pair", [[0.5, 0.0], [0.4999, 0.0], [0.3, 0.0]]),
        ("xy", [[0.5, 0.0], [0.50000006, 0.0], [0.5001, 0.0]]),
        ("xyz", [[0.4, 0.399], [0.4, 0.401], [1.0 / 3.0, 1.0 / 3.0]]),
    ] {
        for param in params {
            let blending = Blending::new(SpaceId::of(space), param);
            let q = blending.sample(&ties, 0.0).get::<Quat>("r").unwrap();
            put([q.x, q.y, q.z, q.w]);
        }
    }
    // A blend of three lengths, 10,000 ticks on: where each clip is, and its markers.
    let mut blending = Blending::new(SpaceId::of("line"), [2.2, 0.0]);
    blending.set_rate(3 * ONE / 2);
    let mut crossed = Vec::new();
    for _ in 0..10_000 {
        blending.step(&library, &mut crossed);
    }
    let sampled = blending.sample(&library, 0.5);
    for (_, time, weight) in sampled.entries() {
        put([
            time,
            weight,
            blending.fraction() as f32,
            crossed.len() as f32,
        ]);
    }
    // Springs far from their start: past 2^64 turns.
    for (turns, ticks) in [(0.1, 1u64 << 40), (0.1, 1 << 62), (1.0e8, 1 << 50)] {
        let w = turns * core::f64::consts::TAU * 60.0;
        let spring = Spring {
            value: 1.0,
            velocity: 0.5,
            ..Spring::new(0.0, (w * w) as f32, 0.0, 1.0)
        };
        let (value, velocity) = spring.at(Tick(ticks), 0.3, 60);
        put([value, velocity, 0.0, 0.0]);
    }
    for (k, c) in [(170.0, 10.0), (100.0, 20.0), (100.0, 50.0)] {
        let mut spring = Spring {
            velocity: -2.0,
            ..Spring::new(3.0, k, c, 1.5)
        };
        spring.retarget(Tick(12), 0.5, -1.0, 60);
        for tick in [0, 12, 13, 30, 90, 600] {
            let (value, velocity) = spring.at(Tick(tick), 0.25, 60);
            put([value, velocity, 0.0, 0.0]);
        }
    }
    let track = Track {
        value: 0.25f32,
        target: 8.0,
        start: Tick(3),
        phase: Phase::ZERO,
        ticks: 16,
        curve: Curve::EaseOut,
    };
    let moved = track.retarget(Tick(9), Phase::from_bits(3 << 14), -2.0, 7);
    for tick in 0..20 {
        put([
            track.at(Tick(tick), 0.5),
            moved.at(Tick(tick), 0.5),
            0.0,
            0.0,
        ]);
    }
    // Every start-phase bit at each precision boundary is part of the cross-architecture pin.
    for ticks in [1, 127, 128, 512, 65_536, 1 << 31] {
        for bits in 0..=u16::MAX {
            for curve in [
                Curve::Linear,
                Curve::EaseIn,
                Curve::EaseOut,
                Curve::EaseInOut,
                Curve::Step,
            ] {
                let track = Track {
                    value: 0.0f32,
                    target: 1.0,
                    start: Tick(3),
                    phase: Phase::from_bits(bits),
                    ticks,
                    curve,
                };
                let end = u64::from(bits) + u64::from(ticks) * 65_536;
                let before = end - 1;
                let prior = bits.saturating_sub(1);
                put([
                    track.at(Tick(3), Phase::from_bits(prior).as_f32()),
                    track.at(Tick(3), Phase::from_bits(bits).as_f32()),
                    track.at(
                        Tick(3 + before / 65_536),
                        Phase::from_bits((before % 65_536) as u16).as_f32(),
                    ),
                    track.at(
                        Tick(3 + end / 65_536),
                        Phase::from_bits((end % 65_536) as u16).as_f32(),
                    ),
                ]);
            }
        }
    }
    for curve in [
        Curve::Linear,
        Curve::EaseIn,
        Curve::EaseOut,
        Curve::EaseInOut,
        Curve::Step,
    ] {
        for i in 0..64 {
            put([curve.ease((i as f32 - 8.0) / 47.0), 0.0, 0.0, 0.0]);
        }
    }
    hash.u64(indexed_run::run(12, 1, 1));
    hash.finish()
}
