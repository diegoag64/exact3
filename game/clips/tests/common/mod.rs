//! A small game that runs clips, and what the checks share.
#![allow(dead_code)]

pub mod table;

use exact_game_clips::{
    advance, fade, sample, Blending, Clip, ClipId, Cursor, Ease, Key, Kind, Library, Mode, Playing,
    Space, SpaceId, ONE,
};
use exact_game_core::data::Seq;
use exact_game_core::math::{sin, Pose, Quat, Vec3};
use exact_game_core::{
    components, CueKind, Data, Game, Identity, Input, Present, Read, Registration, Settings, Sim,
    Transform, World,
};

#[cfg(debug_assertions)]
pub use exact_game_clips::Seeded;

/// A release build has no seeds: its checks run with none.
#[cfg(not(debug_assertions))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
#[data(name = "clips-test.Seeded")]
pub enum Seeded {
    #[default]
    None,
}

/// A library broken by a seed, in a development build.
pub fn seeded(library: Library, seeded: Seeded) -> Library {
    #[cfg(debug_assertions)]
    let library = library.seeded(seeded);
    let _ = seeded;
    library
}

/// A clip sampled with a seed, in a development build.
pub fn sample_at(
    clip: &Clip,
    tick: u32,
    phase: f32,
    seeded: Seeded,
) -> exact_game_clips::Sampled<'_> {
    #[cfg(debug_assertions)]
    let sampled = exact_game_clips::sample_seeded(clip, tick, phase, seeded);
    #[cfg(not(debug_assertions))]
    let sampled = sample(clip, tick, phase);
    let _ = seeded;
    sampled
}

/// A track retargeted with a seed, in a development build; a refusal is a panic.
pub fn retarget<T: exact_game_clips::Affine>(
    track: &exact_game_core::Track<T>,
    now: exact_game_core::Tick,
    phase: f32,
    target: T,
    ticks: u32,
    seeded: Seeded,
) -> exact_game_core::Track<T> {
    #[cfg(not(debug_assertions))]
    use exact_game_clips::Retarget;
    #[cfg(debug_assertions)]
    let moved = exact_game_clips::retarget_seeded(track, now, phase, target, ticks, seeded);
    #[cfg(not(debug_assertions))]
    let moved = track.retarget(now, phase, target, ticks);
    let _ = seeded;
    moved.unwrap()
}

/// The clip of a name.
pub fn id(name: &str) -> ClipId {
    ClipId::of(name)
}

/// A run of a clip from a phase at a rate.
pub fn playing(clip: &str, mode: Mode, rate: i32, phase: u32) -> Playing {
    let mut p = Playing::new(id(clip), mode);
    p.set_rate(rate);
    p.seek(phase);
    p
}

/// A marker crossed: its entity's index, its clip and its index in the clip.
pub const MARKER: CueKind = CueKind::named("clips-test.marker");

/// The markers the latest tick that crossed any crossed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "clips-test.Heard")]
pub struct Heard {
    pub tick: u64,
    pub markers: Seq<[u64; 3], 64>,
    /// Markers past the first 64.
    pub more: u32,
}

/// The frame a cosmetic flipbook shows on an entity: written in `present` alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown(pub i32);

components! {
    resources: [Heard],
    looks: [Shown],
    cues: [MARKER],
}

/// What a test runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
#[data(name = "clips-test.Scene")]
pub enum Scene {
    /// Runs in every mode, root motion, two crossfades and a blend space.
    #[default]
    Mixed,
    /// `entities` runs of a clip without a root, of which `playing` loop and the
    /// rest are finished.
    Rest,
    /// Nothing: a test spawns what it runs.
    Empty,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "clips-test.Args")]
pub struct Args {
    pub scene: Scene,
    pub seeded: Seeded,
    pub entities: u32,
    pub playing: u32,
    /// `present` samples a cosmetic flipbook onto every run.
    pub flipbook: bool,
}

/// The test game's clips: walk, run, wave, idle and three of other lengths, and a
/// blend space over one parameter and one over two.
pub fn library() -> Library {
    let root = |length: u32, x: f32| {
        let cubic = Key::cubic(0, Vec3::ZERO, Vec3::new(0.05, 0.0, 0.0), Vec3::ZERO);
        vec![cubic, Key::linear(length, Vec3::new(x, 0.0, 0.0))]
    };
    let x = |length: u32| vec![Key::linear(0, 0.0f32), Key::linear(length, 1.0f32)];
    let walk = Clip::build("walk", 30)
        .channel("x", Kind::Number, x(30))
        .channel("root", Kind::Vec3, root(30, 3.0))
        .marker(0, "left")
        .marker(15, "right")
        .root("root");
    let run = Clip::build("run", 20)
        .channel("x", Kind::Number, x(20))
        .channel("root", Kind::Vec3, root(20, 4.0))
        .marker(5, "step")
        .marker(15, "step")
        .root("root");
    let quarter = Quat::from_axis_angle(Vec3::Z, core::f32::consts::FRAC_PI_2);
    let wave = Clip::build("wave", 24)
        .channel("x", Kind::Number, x(24))
        .channel(
            "spin",
            Kind::Rotation,
            vec![Key::linear(0, Quat::IDENTITY), Key::linear(24, quarter)],
        )
        .channel(
            "tint",
            Kind::Colour,
            vec![
                Key::linear(0, [1.0f32, 0.0, 0.0, 1.0]),
                Key::step(12, [0.0f32, 1.0, 0.0, 1.0]),
            ],
        )
        .channel(
            "frame",
            Kind::Frame,
            vec![Key::step(0, 0), Key::step(8, 1), Key::step(16, 2)],
        )
        .marker(0, "start")
        .marker(12, "middle")
        .marker(24, "end");
    let idle = Clip::build("idle", 40)
        .channel("x", Kind::Number, x(40))
        .marker(10, "blink");
    let short = Clip::build("short", 20)
        .channel("x", Kind::Number, x(20))
        .marker(0, "a");
    let middle = Clip::build("middle", 30)
        .channel("x", Kind::Number, x(30))
        .marker(0, "b");
    let long = Clip::build("long", 50)
        .channel("x", Kind::Number, x(50))
        .marker(0, "c");
    let clips = [walk, run, wave, idle, short, middle, long].map(|d| d.finish().unwrap());
    let gait = Space::line(
        "gait",
        &[(0.0, id("idle")), (1.0, id("walk")), (2.0, id("run"))],
    );
    let plane = Space::plane(
        "plane",
        &[
            ([0.0, 0.0], id("short")),
            ([1.0, 0.0], id("middle")),
            ([0.0, 1.0], id("long")),
            ([1.0, 1.0], id("walk")),
        ],
        &[[0, 1, 2], [1, 3, 2]],
    );
    Library::new(clips.to_vec(), vec![gait, plane]).unwrap()
}

pub struct Stage;

impl Game for Stage {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_clips::list())
            .list(list())
    }

    fn setup(w: &mut World, args: &Args) {
        w.insert_resource(seeded(library(), args.seeded));
        w.insert_resource(Heard::default());
        let at = |x: f32| {
            Transform(Pose {
                translation: Vec3::new(x, 0.0, 0.0),
                ..Pose::IDENTITY
            })
        };
        match args.scene {
            Scene::Mixed => {
                w.spawn((playing("walk", Mode::Loop, ONE, 0), at(0.0)));
                let wave = playing("wave", Mode::PingPong, ONE * 3 / 2, 0);
                w.spawn((wave, at(2.0)));
                w.spawn(playing("idle", Mode::Once, ONE / 2, 0));
                let back = playing("run", Mode::Loop, -ONE, 7 * ONE as u32);
                w.spawn((back, at(5.0)));
                let gait = Blending::new(SpaceId::of("gait"), [0.5, 0.0]);
                w.spawn((gait, at(9.0)));
            }
            Scene::Rest => {
                // A finished run: a once run that has crossed its end.
                let mut finished = playing("idle", Mode::Once, ONE, 39 * ONE as u32);
                finished.step(&w.resource::<Library>(), &mut Vec::new());
                assert!(finished.done(), "{finished:?}");
                for i in 0..args.entities {
                    let playing = match i < args.playing {
                        true => playing("idle", Mode::Loop, ONE, 0),
                        false => finished,
                    };
                    w.spawn(playing);
                }
            }
            Scene::Empty => {}
        }
    }

    fn tick(w: &mut World, _: &Input, args: &Args) {
        if args.scene == Scene::Mixed {
            let now = w.tick().0;
            let entity = |w: &World, index| w.query::<&Playing>().iter().map(|(e, _)| e).nth(index);
            if now == 20 {
                let e = entity(w, 0).unwrap();
                fade(w, e, Playing::new(id("run"), Mode::Loop), 12, Ease::InOut);
            }
            if now == 50 {
                let e = entity(w, 1).unwrap();
                fade(w, e, Playing::new(id("walk"), Mode::Once), 8, Ease::Linear);
            }
            let param = 1.0 + sin(now as f32 * 0.05);
            w.query::<&mut Blending>()
                .for_each(|mut b| b.param = [param, 0.0]);
        }
        let crossed = advance(w);
        let mut heard = Heard {
            tick: w.tick().0,
            ..Heard::default()
        };
        for c in &crossed {
            w.cue(MARKER, Some(c.entity), [c.clip.0, c.marker.into()]);
            let marker = [c.entity.index.into(), c.clip.0, c.marker.into()];
            if heard.markers.push(marker).is_err() {
                heard.more += 1;
            }
        }
        if !crossed.is_empty() {
            *w.resource_mut::<Heard>() = heard;
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let library = w.resource::<Library>();
        let flipbook = Clip::flipbook("blink", &[4, 5, 6, 7], 3).unwrap();
        p.each_always::<Playing>(w, |_, playing, out| {
            let _ = playing.sample(&library, 0.5).get::<f32>("x");
            let cursor = Cursor::new(exact_game_core::Tick(0));
            let shown = cursor.sample(&flipbook, w.tick(), 0.0).get::<i32>("frame");
            let _ = sample(library.clip(playing.clip()), 3, 0.5);
            out.look(Shown(shown.unwrap()));
        });
    }
}

/// A simulation of the test game.
pub fn sim(args: Args) -> Sim {
    let identity = Identity {
        logic: 0,
        content: library().digest(),
    };
    Sim::new::<Stage>(args, 7, identity).unwrap()
}

/// The markers the tick just run crossed: entity index, clip and marker.
pub fn heard(sim: &Sim) -> Vec<[u64; 3]> {
    let heard = sim.world().resource::<Heard>();
    match heard.tick + 1 == sim.tick().0 {
        true => [&heard.markers[..], &[[u64::MAX, heard.more.into(), 0]]].concat(),
        false => Vec::new(),
    }
}

/// A generator of test cases: SplitMix64.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..n`.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Fails a check with a message.
#[macro_export]
macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        let held: bool = $cond;
        if !held {
            return Err(format!($($why)+));
        }
    };
}
