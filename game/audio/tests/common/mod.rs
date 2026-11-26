//! The games the audio checks run, and a host that turns what a simulation hands
//! over into commands, queues them on a mixer and renders.
#![allow(dead_code)]

pub mod stream;

use exact_game_audio::Fault as AudioFault;
use exact_game_audio::{self as audio, *};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;

pub type Check = Result<(), String>;

#[macro_export]
macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        let holds: bool = $cond;
        if !holds {
            return Err(format!($($why)+));
        }
    };
}

pub fn text<E: std::fmt::Display>(error: E) -> String {
    error.to_string()
}

/// Requires a check to refuse a seeded failure, and for the reason named.
#[track_caller]
pub fn refused(check: Check, why: &str) {
    let found = check.expect_err("the check passed a seeded failure");
    println!("refused: {found}");
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

pub const RATE: u32 = 48_000;
pub const HZ: u32 = 60;
/// Frames in a tick.
pub const TICK: u64 = (RATE / HZ) as u64;
/// The boundary fade at 48 kHz: a millisecond.
pub const FADE: u64 = 48;

pub const MUSIC: BusId = BusId::named("music");
pub const EFFECTS: BusId = BusId::named("effects");
/// A 440 Hz sine of a tenth of a second: six ticks.
pub const BEEP: SoundId = SoundId::named("beep");
/// A 110 Hz triangle, for a voice.
pub const DRONE: SoundId = SoundId::named("drone");
/// A constant half, for a voice whose gain moves.
pub const LEVEL: SoundId = SoundId::named("level");

pub fn sounds() -> Audio {
    let tone = |wave, hz, seconds| {
        let envelope = Envelope::default();
        Source::Oscillator(Oscillator {
            wave,
            hz,
            seconds,
            envelope,
        })
    };
    Audio::new()
        .bus("music")
        .bus("effects")
        .sound("beep", tone(Wave::Sine, 440.0, 0.1))
        .sound("drone", tone(Wave::Triangle, 110.0, 1.0))
        .sound(
            "level",
            Source::Samples(Samples::mono(RATE, vec![16_384; 480])),
        )
}

pub fn mixer(seed: Option<AudioFault>) -> Mixer {
    mixer_of(RATE, &sounds(), seed)
}

pub fn mixer_of(rate: u32, audio: &Audio, seed: Option<AudioFault>) -> Mixer {
    match seed {
        #[cfg(debug_assertions)]
        Some(seed) => Mixer::seeded(rate, audio, seed),
        _ => Mixer::new(rate, audio),
    }
}

/// A mixer that plays history 1 from tick 0 at 60 ticks a second, and its stream.
pub fn begun(seed: Option<AudioFault>) -> (Mixer, Stream) {
    let (mut mixer, mut stream) = (mixer(seed), Stream::begin(1, Tick(0), RATE, HZ));
    mixer.push(&stream.batch([])).unwrap();
    (mixer, stream)
}

/// Renders a range of ticks and returns what was rendered.
pub fn rendered(mixer: &mut Mixer, ticks: std::ops::Range<u64>) -> Result<Rendered, String> {
    let mut out = Rendered::default();
    let range = Tick(ticks.start)..Tick(ticks.end);
    mixer.render(range, HZ, &mut out).map_err(text)?;
    Ok(out)
}

/// A one-shot a tick plays.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct ShotAt {
    pub tick: u64,
    pub sound: SoundId,
    pub bus: BusId,
    pub gain: Gain,
    /// Where its source entity is, if it has one.
    pub place: Option<Vec3>,
}

pub fn beep(tick: u64, bus: BusId, gain: f32, place: Option<Vec3>) -> ShotAt {
    ShotAt {
        tick,
        sound: BEEP,
        bus,
        gain: Gain::new(gain),
        place,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Data)]
pub struct ShotArgs {
    #[data(owned)]
    pub shots: Vec<ShotAt>,
}

/// The entity a shot sounds from.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Emitter {
    pub shot: u32,
}

/// The entity that hears.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Ears {
    pub on: bool,
}

/// An entity that hums while it is alive.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Hummer {
    pub sound: SoundId,
    pub pitch: f32,
    /// The tick its gain starts to fall from one to zero, over six ticks. Zero: never.
    pub fade: u64,
}

/// What the world's scope declares: this many instances, the first of which changes
/// pitch at every tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Chorus {
    pub instances: u32,
}

/// What a host wrote into the world: the seeded failure of check 3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Heard {
    pub voices: u32,
}

components! {
    saved: [Emitter, Ears, Hummer],
    resources: [Chorus, Heard],
}

fn placed(place: Vec3) -> Transform {
    Transform(Pose {
        translation: place,
        ..Pose::IDENTITY
    })
}

/// One-shots at ticks, from sources the setup places, heard by an entity at the origin.
pub struct Shots;

impl Game for Shots {
    type Args = ShotArgs;

    fn registration() -> Registration {
        Registration::new().list(audio::list()).list(list())
    }

    fn setup(w: &mut World, args: &ShotArgs) {
        w.spawn((Ears { on: true }, Transform(Pose::IDENTITY)));
        for (i, shot) in args.shots.iter().enumerate() {
            if let Some(place) = shot.place {
                w.spawn((Emitter { shot: i as u32 }, placed(place)));
            }
        }
    }

    fn tick(w: &mut World, _: &Input, args: &ShotArgs) {
        let emitters: Vec<(Entity, u32)> = w
            .query::<&Emitter>()
            .iter()
            .map(|(e, emitter)| (e, emitter.shot))
            .collect();
        for (i, shot) in args.shots.iter().enumerate() {
            if shot.tick != w.tick().0 {
                continue;
            }
            let mut play = audio::play(w, shot.sound).bus(shot.bus).gain(shot.gain);
            if let Some((source, _)) = emitters.iter().find(|(_, n)| *n == i as u32) {
                play = play.at(*source);
            }
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Ears>(w, |_, _, out| {
            out.look(Listener);
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct HumArgs {
    pub sound: SoundId,
    pub spawn: u64,
    /// The tick the hummer's pitch doubles, or, when it walks, it moves to `to`.
    pub change: u64,
    pub despawn: u64,
    pub fade: u64,
    /// The tick the hummer's transform is removed. Zero: never.
    pub unplace: u64,
    pub instances: u32,
    /// Where the hummer is, if it is placed, and where it moves at `change`.
    pub at: Option<Vec3>,
    pub to: Option<Vec3>,
}

impl Default for HumArgs {
    fn default() -> HumArgs {
        HumArgs {
            sound: DRONE,
            spawn: 5,
            change: 20,
            despawn: 50,
            fade: 0,
            unplace: 0,
            instances: 0,
            at: None,
            to: None,
        }
    }
}

/// An entity that hums from `spawn` to `despawn`, whose pitch changes at `change`; a
/// press of `spawn` adds another; and the world's scope's instances.
pub struct Hum;

impl Game for Hum {
    type Args = HumArgs;

    fn registration() -> Registration {
        Registration::new().list(audio::list()).list(list())
    }

    fn setup(w: &mut World, args: &HumArgs) {
        w.insert_resource(Chorus {
            instances: args.instances,
        });
        w.insert_resource(Heard::default());
    }

    fn tick(w: &mut World, input: &Input, args: &HumArgs) {
        let now = w.tick().0;
        let hummer = |pitch, fade| Hummer {
            sound: args.sound,
            pitch,
            fade,
        };
        if now == args.spawn {
            let entity = w.spawn((hummer(1.0, args.fade),));
            if let Some(at) = args.at {
                w.insert(entity, placed(at));
            }
        }
        if input.player(Player(0)).pressed("spawn") {
            w.spawn((hummer(1.5, 0),));
        }
        let hummers: Vec<Entity> = w.query::<&Hummer>().iter().map(|(e, _)| e).collect();
        for entity in hummers {
            if now == args.change {
                match args.to {
                    Some(to) => w.insert(entity, placed(to)),
                    None => w.require_mut::<Hummer>(entity).pitch = 2.0,
                }
            }
            if now == args.unplace {
                w.remove::<Transform>(entity);
            }
            if now == args.despawn {
                w.despawn(entity);
            }
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Hummer>(w, |_, hummer, out| {
            let mut voice = Voice::new(hummer.sound).bus(MUSIC).pitch(hummer.pitch);
            if hummer.fade > 0 {
                voice = voice.gain_track(Track {
                    value: 1.0,
                    target: 0.0,
                    start: Tick(hummer.fade),
                    phase: Default::default(),
                    ticks: 6,
                    curve: Curve::Linear,
                });
            }
            out.look(voice);
        });
        p.global(|out| {
            let instances = out.resource::<Chorus>(w).instances;
            let moving = 1.0 + (w.tick().0 % 8) as f32 * 0.125;
            for i in 0..instances {
                let pitch = if i == 0 { moving } else { 1.0 };
                let voice = Voice::new(DRONE).bus(MUSIC).pitch(pitch);
                out.instance(&i).look(voice);
            }
        });
    }
}

pub fn press(sim: &mut Sim, at: u64, action: &str) -> Check {
    let kind = InputKind::Pressed(action.into());
    let event = InputEvent {
        at: Tick(at),
        player: Player(0),
        kind,
    };
    sim.input(event).map_err(text)
}

/// What a host of one simulation keeps: its delivery, the serial and revision it
/// has read up to, its history's stream and a mixer.
pub struct Host {
    pub delivery: Delivery,
    pub serial: u64,
    pub revision: Revision,
    pub stream: Stream,
    /// Every command made, in order.
    pub made: Vec<AudioCommand>,
    /// Rows the command builder inspected (development builds only): of the looks,
    /// and of the poses.
    pub inspected: u64,
    pub poses_read: u64,
    pub mixer: Mixer,
    /// Every frame rendered, left then right.
    pub heard: Vec<f32>,
    /// Each render's timeline of sounds.
    pub spans: Vec<Span>,
    /// The tick the next render starts at.
    pub next: Tick,
    pub seed: Option<AudioFault>,
    pub out: Rendered,
}

impl Host {
    pub fn new(sim: &Sim, mixer: Mixer) -> Host {
        let mut host = Host {
            delivery: Delivery::new(sim.lifetime()),
            serial: 0,
            revision: Revision(0),
            stream: Stream::begin(1, sim.tick(), RATE, HZ),
            made: Vec::new(),
            inspected: 0,
            poses_read: 0,
            mixer,
            heard: Vec::new(),
            spans: Vec::new(),
            next: sim.tick(),
            seed: None,
            out: Rendered::default(),
        };
        host.send(Vec::new()).expect("a new history is taken");
        host
    }

    /// Runs `n` ticks, presenting after the last two, and pushes every command made
    /// from what each present and the delivery handed over.
    pub fn advance(&mut self, sim: &mut Sim, n: u64) -> Check {
        let mut synced = Ok(());
        sim.advance_with(n, &Settings::default(), &mut |sim| {
            synced = synced.clone().and_then(|_| self.sync(sim));
        });
        synced?;
        let delivered = sim.deliver(&mut self.delivery, Policy::Live);
        self.send(Commands::from_delivery(&delivered.map_err(text)?))
    }

    /// Makes the commands for what changed since the last sync, and pushes them.
    pub fn sync(&mut self, sim: &Sim) -> Check {
        let read = sim.world();
        let (looks, placed) = (sim.looks(), self.stream.placed());
        let (made, [inspected, poses]) = made(
            looks,
            (self.serial, self.revision),
            &read,
            placed,
            self.seed,
        );
        (self.serial, self.revision) = (looks.serial(), read.revision());
        self.inspected += inspected;
        self.poses_read += poses;
        self.send(made)
    }

    /// Numbers commands into the next batch and pushes it.
    pub fn send(&mut self, made: Vec<AudioCommand>) -> Check {
        self.made.extend(made.iter().copied());
        let batch = self.stream.batch(made);
        self.mixer.push(&batch).map_err(text)
    }

    /// Goes back to a checkpoint, presents the restored state before any tick runs
    /// again, and pushes the rebuild that present makes.
    pub fn restore(&mut self, sim: &mut Sim, checkpoint: &Checkpoint) -> Check {
        sim.restore(checkpoint).map_err(text)?;
        sim.present(&Settings::default());
        self.sync(sim)
    }

    /// Renders every tick run since the last render.
    pub fn render(&mut self, sim: &Sim) -> Result<&Rendered, String> {
        let ticks = self.next..sim.tick().max(self.next);
        self.next = ticks.end;
        let out = &mut self.out;
        self.mixer.render(ticks, HZ, out).map_err(text)?;
        self.heard.extend(&out.samples);
        self.spans.extend(&out.sounds);
        Ok(out)
    }
}

/// The command builder's commands, seeded and counted in a development build; a
/// release build counts nothing and breaks nothing.
fn made(
    looks: &Looks,
    (since, revision): (u64, Revision),
    read: &Read,
    placed: &[Entity],
    seed: Option<AudioFault>,
) -> (Vec<AudioCommand>, [u64; 2]) {
    #[cfg(debug_assertions)]
    return Commands::seeded((looks, since, read), (revision, placed), seed);
    #[cfg(not(debug_assertions))]
    {
        let _ = seed;
        let mut made = Commands::from_looks(looks, since, read);
        made.extend(Commands::from_poses(looks, revision, read, placed));
        (made, [0; 2])
    }
}

/// The one-shot starts in a stream: each one's tick and key.
pub fn plays(made: &[AudioCommand]) -> Vec<(Tick, CueKey)> {
    let play = |c: &AudioCommand| match c.kind {
        AudioKind::Play { key, .. } => Some((c.at, key)),
        _ => None,
    };
    made.iter().filter_map(play).collect()
}

/// A voice's starts, changes and stops in a stream, by tick.
pub fn voice_commands(made: &[AudioCommand], of: VoiceKey) -> Vec<(Tick, &'static str)> {
    let what = |c: &AudioCommand| match c.kind {
        AudioKind::Start { key, .. } if key == of => Some((c.at, "start")),
        AudioKind::Change { key, .. } if key == of => Some((c.at, "change")),
        AudioKind::Stop { key } if key == of => Some((c.at, "stop")),
        _ => None,
    };
    made.iter().filter_map(what).collect()
}

/// The largest absolute sample of one channel over a range of ticks.
pub fn peak(heard: &[f32], first: u64, ticks: std::ops::Range<u64>, channel: usize) -> f32 {
    let (from, to) = (
        (ticks.start * TICK - first) as usize,
        (ticks.end * TICK - first) as usize,
    );
    let frames = heard[from * 2..to * 2].chunks(2);
    frames.map(|f| f[channel].abs()).fold(0.0, f32::max)
}

pub fn same_bits(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}
