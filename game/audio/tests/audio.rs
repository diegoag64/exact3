//! The audio crate's acceptance check: sound made by small games, carried as one
//! stream of commands, and rendered offline to samples and a timeline.
//!
//! Each check is a function that returns what it found wrong. Its test runs it on
//! the crate as it is; a `seeded_` test breaks one behaviour and requires the same
//! function to refuse it, for the stated reason. The work check (8) is
//! `tests/work.rs`, which counts allocations.

#[macro_use]
mod common;

use common::*;
use exact_game_audio as audio;
use exact_game_audio::Fault as AudioFault;
use exact_game_audio::*;
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::Fault;
use exact_game_core::*;

/// The digest of the fixed stream's two seconds (`common/stream.rs`), the same on
/// every architecture. `scripts/three-architectures` reads it from here.
const PINNED_DIGEST: u64 = 0x7476_4387_4a81_c314;

fn inject(_sim: &Sim, _fault: Option<Fault>) {
    #[cfg(debug_assertions)]
    if let Some(fault) = _fault {
        _sim.inject(fault);
    }
}

fn one_shots(spans: &[Span]) -> Vec<Span> {
    let one = |s: &&Span| matches!(s.key, SoundKey::OneShot(_));
    spans.iter().filter(one).copied().collect()
}

// 1. A cue is heard once.

fn heard_once(fault: Option<Fault>, seed: Option<AudioFault>) -> Check {
    let args = ShotArgs {
        shots: vec![beep(30, EFFECTS, 1.0, None)],
    };
    let start = || Sim::new::<Shots>(args.clone(), 1, Identity::default()).map_err(text);
    let mut sim = start()?;
    let mut host = Host::new(&sim, mixer(None));
    for _ in 0..60 {
        host.advance(&mut sim, 1)?;
    }
    let made = plays(&host.made);
    ensure!(
        made.len() == 1 && made[0].0 == Tick(30),
        "a continuous run made the starts {made:?}"
    );
    let heard = one_shots(&host.render(&sim)?.sounds);
    ensure!(
        heard.len() == 1 && heard[0].onset == 30 * TICK,
        "a continuous run's render shows the one-shots {heard:?}"
    );

    let mut sim = start()?;
    inject(&sim, fault);
    let mut host = Host::new(&sim, mixer(None));
    sim.hold_confirmation();
    host.advance(&mut sim, 25)?;
    let checkpoint = sim.checkpoint();
    for _ in 25..40 {
        host.advance(&mut sim, 1)?;
    }
    host.restore(&mut sim, &checkpoint)?;
    for _ in 25..40 {
        host.advance(&mut sim, 1)?;
    }
    sim.confirm(Tick(39)).map_err(text)?;
    host.advance(&mut sim, 20)?;
    let again = plays(&host.made);
    ensure!(
        again == made,
        "a rolled-back run made {} starts: {again:?}",
        again.len()
    );
    let heard = one_shots(&host.render(&sim)?.sounds);
    ensure!(
        heard.len() == 1 && heard[0].onset == 30 * TICK && heard[0].bus == EFFECTS,
        "a rolled-back run's render shows the one-shots {heard:?}"
    );

    // The sequence is what makes a command the same command: pushed again, at once,
    // or after it was heard and a thousand others were pushed, it is not taken again.
    let (mut twice, mut stream) = begun(seed);
    let shot = stream.batch(
        host.made
            .iter()
            .copied()
            .filter(|c| plays(&[*c]).len() == 1),
    );
    twice.push(&shot).map_err(text)?;
    twice.push(&shot).map_err(text)?;
    let first = rendered(&mut twice, 0..60)?;
    let others = (0..1000).map(|n| {
        let key = CueKey {
            tick: Tick(10_000),
            kind: PLAY.id,
            source: None,
            n,
        };
        let play = Play {
            sound: BEEP,
            bus: EFFECTS,
            gain: Gain::UNITY,
            pitch: Pitch::UNITY,
            place: None,
        };
        AudioCommand::at(Tick(10_000), AudioKind::Play { key, play })
    });
    twice.push(&stream.batch(others)).map_err(text)?;
    twice.push(&shot).map_err(text)?;
    let again = rendered(&mut twice, 60..120)?;
    let heard = one_shots(&first.sounds).len() + one_shots(&again.sounds).len();
    ensure!(
        heard == 1 && first.repeated + again.repeated == 2,
        "a one-shot pushed again at once and after a thousand others sounded {heard} times"
    );
    Ok(())
}

#[test]
fn a_cue_is_heard_once_across_a_rollback() {
    heard_once(None, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_commands_built_from_undelivered_cues_are_refused() {
    refused(
        heard_once(Some(Fault::DeliverUnconfirmed), None),
        "a rolled-back run made 2 starts",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_sequence_whose_protection_ages_out_is_refused() {
    refused(
        heard_once(None, Some(AudioFault::AgeOut)),
        "after a thousand others sounded 2 times",
    );
}

// 2. A voice follows its look, and a restore forgets what it abandoned.

fn hummer(index: u32) -> VoiceKey {
    VoiceKey::Entity(Entity {
        index,
        generation: 0,
    })
}

fn follows_its_look(seed: Option<AudioFault>) -> Check {
    let args = HumArgs::default();
    let start = || Sim::new::<Hum>(args, 1, Identity::default()).map_err(text);
    let mut sim = start()?;
    let mut host = Host::new(&sim, mixer(seed));
    host.seed = seed;
    for _ in 0..60 {
        host.advance(&mut sim, 1)?;
        host.render(&sim)?;
    }
    let made = voice_commands(&host.made, hummer(0));
    let expected = [(Tick(5), "start"), (Tick(20), "change"), (Tick(50), "stop")];
    ensure!(made == expected, "the voice's commands are {made:?}");
    let heard: Vec<_> = host.spans.iter().filter(|s| s.end.is_some()).collect();
    let span = heard
        .iter()
        .find(|s| s.key == SoundKey::Voice(hummer(0)))
        .ok_or("the voice is in no span that ended")?;
    ensure!(
        span.onset == 5 * TICK && span.end == Some(50 * TICK + FADE) && span.bus == MUSIC,
        "the voice sounded {span:?}"
    );
    let continuous = host.heard.clone();

    // Ticks 25 to 34 are rendered with a second hummer from tick 30, which an input
    // the run after the restore does not have.
    let mut sim = start()?;
    let mut host = Host::new(&sim, mixer(seed));
    host.seed = seed;
    sim.hold_confirmation();
    for _ in 0..25 {
        host.advance(&mut sim, 1)?;
        host.render(&sim)?;
    }
    let checkpoint = sim.checkpoint();
    press(&mut sim, 30, "spawn")?;
    for _ in 25..35 {
        host.advance(&mut sim, 1)?;
        host.render(&sim)?;
    }
    ensure!(
        voice_commands(&host.made, hummer(1)) == [(Tick(30), "start")],
        "the abandoned pass did not start its hummer"
    );
    host.restore(&mut sim, &checkpoint)?;
    for _ in 25..60 {
        host.advance(&mut sim, 1)?;
        host.render(&sim)?;
    }
    let extra = host
        .spans
        .iter()
        .filter(|s| s.key == SoundKey::Voice(hummer(1)));
    let extra: Vec<_> = extra
        .map(|s| (s.onset, s.end))
        .filter(|s| s.1.is_some())
        .collect();
    ensure!(
        extra == [(30 * TICK, Some(35 * TICK))],
        "the abandoned voice sounded {extra:?}, not for ticks 30 to 34"
    );
    let after = (35 * TICK * 2) as usize;
    ensure!(
        same_bits(&host.heard[after..], &continuous[after..]),
        "after a restore the render of ticks 35 to 60 differs from a continuous run's"
    );

    // A voice queued for tick 30 and never rendered, and no voice after the restore.
    let args = HumArgs {
        spawn: 1_000,
        ..HumArgs::default()
    };
    let mut sim = Sim::new::<Hum>(args, 1, Identity::default()).map_err(text)?;
    let mut host = Host::new(&sim, mixer(seed));
    host.seed = seed;
    sim.hold_confirmation();
    host.advance(&mut sim, 25)?;
    host.render(&sim)?;
    let checkpoint = sim.checkpoint();
    press(&mut sim, 30, "spawn")?;
    for _ in 25..40 {
        host.advance(&mut sim, 1)?;
    }
    host.restore(&mut sim, &checkpoint)?;
    for _ in 25..40 {
        host.advance(&mut sim, 1)?;
    }
    let rendered = host.render(&sim)?;
    let silent = rendered.master().iter().all(|l| l.silent);
    ensure!(
        silent && rendered.sounds.is_empty(),
        "after a restore, a voice queued for an abandoned tick sounded: {:?}",
        rendered.sounds
    );
    Ok(())
}

#[test]
fn a_voice_starts_changes_and_stops_with_its_look_and_is_rebuilt_after_a_restore() {
    follows_its_look(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_voice_that_outlives_its_scope_is_refused() {
    refused(
        follows_its_look(Some(AudioFault::VoiceOutlivesScope)),
        "the voice's commands are",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rebuild_that_keeps_what_was_queued_is_refused() {
    refused(
        follows_its_look(Some(AudioFault::RebuildKeepsQueued)),
        "a voice queued for an abandoned tick sounded",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rebuild_that_keeps_an_abandoned_voice_is_refused() {
    refused(
        follows_its_look(Some(AudioFault::RebuildKeepsStarted)),
        "the abandoned voice sounded",
    );
}

// 3. Presentation's sounds are in no hash.

fn in_no_hash(host_saves_voices: bool) -> Check {
    let args = HumArgs {
        instances: 4,
        ..HumArgs::default()
    };
    let start = || Sim::new::<Hum>(args, 1, Identity::default()).map_err(text);
    let (mut presented, mut stepped) = (start()?, start()?);
    let mut host = Host::new(&presented, mixer(None));
    for tick in 0..60 {
        host.advance(&mut presented, 1)?;
        if host_saves_voices {
            let voices = presented.looks().len() as u32;
            presented.edit(|w| w.resource_mut::<Heard>().voices = voices);
        }
        stepped.step(1);
        ensure!(
            presented.hash() == stepped.hash(),
            "the world's hash differs at tick {tick} with present's voices"
        );
    }
    let started = host
        .made
        .iter()
        .filter(|c| matches!(c.kind, AudioKind::Start { .. }));
    ensure!(started.count() == 5, "present declared no voices to hash");
    ensure!(
        presented.save() == stepped.save(),
        "a save of the presented world holds what present declared"
    );
    Ok(())
}

#[test]
fn presentations_sounds_are_in_no_hash_and_no_save() {
    in_no_hash(false).unwrap();
}

#[test]
fn seeded_a_host_that_saves_its_voices_is_refused() {
    refused(in_no_hash(true), "the world's hash differs at tick");
}

// 4. The timeline is what was asked.

/// Runs the shots for thirty ticks with commands of the host's own, and renders.
fn shots(
    seed: Option<AudioFault>,
    shots: Vec<ShotAt>,
    own: Vec<AudioCommand>,
) -> Result<Rendered, String> {
    let mut sim = Sim::new::<Shots>(ShotArgs { shots }, 1, Identity::default()).map_err(text)?;
    let mut host = Host::new(&sim, mixer(seed));
    host.send(own)?;
    for _ in 0..30 {
        host.advance(&mut sim, 1)?;
    }
    Ok(host.render(&sim)?.clone())
}

fn peak_over(levels: &[Level], ticks: std::ops::Range<usize>) -> f32 {
    levels[ticks].iter().map(|l| l.peak).fold(0.0, f32::max)
}

fn timeline(seed: Option<AudioFault>) -> Check {
    let r = shots(seed, vec![beep(10, EFFECTS, 0.5, None)], vec![])?;
    let effects = r.bus(EFFECTS);
    let peak = peak_over(effects, 10..16);
    ensure!(
        (peak - 0.5).abs() <= 0.005,
        "a beep at gain 0.5 peaks at {peak} on effects"
    );
    let sounding = effects.iter().map(|l| !l.silent).collect::<Vec<_>>();
    let expected = (0..30).map(|t| (10..16).contains(&t)).collect::<Vec<_>>();
    ensure!(
        sounding == expected,
        "effects sounds at the ticks {sounding:?}"
    );
    ensure!(r.bus(MUSIC).iter().all(|l| l.silent), "music is not silent");
    let master = peak_over(r.master(), 0..30);
    ensure!(
        (master - 0.5).abs() <= 0.005,
        "the master peaks at {master}"
    );
    let heard = one_shots(&r.sounds);
    let span = (heard[0].onset, heard[0].end, heard[0].bus);
    ensure!(
        heard.len() == 1 && span == (10 * TICK, Some(16 * TICK), EFFECTS),
        "the timeline shows {heard:?}"
    );

    let full = |tick| beep(tick, EFFECTS, 1.0, None);
    let r = shots(seed, vec![full(10), full(10)], vec![])?;
    let clipped: u32 = r.master().iter().map(|l| l.clipped).sum();
    let at_one = r.samples.iter().filter(|s| s.abs() == 1.0).count() as u32;
    ensure!(
        clipped > 1000 && clipped == at_one,
        "two beeps at full gain clipped {clipped} samples, and {at_one} are at one"
    );
    ensure!(
        r.samples.iter().all(|s| s.abs() <= 1.0),
        "a sample is beyond one"
    );
    let peak = peak_over(r.bus(EFFECTS), 10..16);
    ensure!((peak - 2.0).abs() <= 0.02, "two beeps peak at {peak}");

    let mute = AudioCommand::at(
        Tick(0),
        AudioKind::BusGain {
            bus: EFFECTS,
            gain: Gain::ZERO,
        },
    );
    let r = shots(seed, vec![beep(10, EFFECTS, 0.5, None)], vec![mute])?;
    let peak = peak_over(r.bus(EFFECTS), 0..30);
    ensure!(
        r.bus(EFFECTS).iter().all(|l| l.silent) && r.master().iter().all(|l| l.silent),
        "a bus gain of zero left effects at peak {peak}"
    );
    Ok(())
}

#[test]
fn the_timeline_shows_each_bus_and_sound_as_asked() {
    timeline(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_mixer_that_ignores_bus_gain_is_refused() {
    refused(
        timeline(Some(AudioFault::IgnoreBusGain)),
        "a bus gain of zero left effects",
    );
}

// 5. Spatial.

/// The stated curve: the level falls as one over the distance, from one unit out.
fn attenuation(distance: f32) -> f32 {
    1.0 / distance.max(1.0)
}

fn spatial(seed: Option<AudioFault>) -> Check {
    let at = |x, z| Some(Vec3::new(x, 0.0, z));
    let shots = vec![
        beep(10, EFFECTS, 1.0, at(-2.0, -2.0)),
        beep(20, EFFECTS, 1.0, at(-4.0, -4.0)),
        beep(26, EFFECTS, 1.0, at(3.0, 0.0)),
    ];
    let r = self::shots(seed, shots, vec![])?;
    let first = r.first;
    let (left, right) = (
        peak(&r.samples, first, 10..16, 0),
        peak(&r.samples, first, 10..16, 1),
    );
    ensure!(
        left > 2.0 * right,
        "a source to the left is heard {left} left and {right} right"
    );
    let far = peak(&r.samples, first, 20..26, 0);
    let expected = attenuation(32f32.sqrt()) / attenuation(8f32.sqrt());
    let ratio = far / left;
    ensure!(
        (ratio / expected - 1.0).abs() <= 0.01,
        "at twice the distance the level is {ratio} of what it was, not {expected}"
    );
    let (left, right) = (
        peak(&r.samples, first, 26..30, 0),
        peak(&r.samples, first, 26..30, 1),
    );
    ensure!(
        right > 0.3 && left < 1e-6,
        "a source to the right is heard {left} left and {right} right"
    );
    Ok(())
}

#[test]
fn a_placed_source_is_panned_and_attenuated_by_the_stated_curve() {
    spatial(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_attenuation_that_ignores_distance_is_refused() {
    refused(
        spatial(Some(AudioFault::NoDistance)),
        "at twice the distance",
    );
}

#[test]
fn a_voice_follows_its_source_as_it_moves() {
    let args = HumArgs {
        at: Some(Vec3::new(-2.0, 0.0, 0.0)),
        to: Some(Vec3::new(-4.0, 0.0, 0.0)),
        ..HumArgs::default()
    };
    let mut sim = Sim::new::<Hum>(args, 1, Identity::default()).unwrap();
    let mut host = Host::new(&sim, mixer(None));
    for _ in 0..40 {
        host.advance(&mut sim, 1).unwrap();
    }
    let rendered = host.render(&sim).unwrap().clone();
    let hummer = hummer(0);
    let moved = host.made.iter().any(|c| {
        c.at == Tick(20)
            && matches!(c.kind, AudioKind::Change { key, voice } if key == hummer && voice.place == Some(Vec3::new(-4.0, 0.0, 0.0)))
    });
    assert!(
        moved,
        "no change moved the voice at tick 20: {:?}",
        host.made
    );
    let near = peak(&rendered.samples, 0, 10..20, 0);
    let far = peak(&rendered.samples, 0, 25..40, 0);
    assert!((far / near - 0.5).abs() <= 0.005, "{far} / {near}");
}

/// Where each source of a [`Nest`] is placed: a seeded nest places its cues by
/// their transforms alone (1), or by carrying each up its parents from the source
/// (2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct NestArgs {
    seed: u8,
}

/// One-shots at tick 1 from sources under parents, heard from the origin: a child at
/// x = −1 under a parent the tick moves from x = 10 to 20 before it plays; a leaf
/// under a parent turned 45° under one stretched twice along x, a chain whose product
/// shears; a leaf at x = 1 under an entity with no transform, under one at x = 3;
/// and a leaf at x = 1/1024 under a child at x = −65,536 of a root at x = 65,536,
/// whose parents cancel only when composed from the root down.
struct Nest;

fn posed(translation: Vec3, rotation: Quat, scale: Vec3) -> Transform {
    Transform(Pose {
        translation,
        rotation,
        scale,
    })
}

impl Game for Nest {
    type Args = NestArgs;

    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_audio::list())
            .list(common::list())
    }

    fn setup(w: &mut World, _: &NestArgs) {
        let (x, one) = (|x| Vec3::new(x, 0.0, 0.0), Vec3::ONE);
        let to = |w: &mut World, child, parent| w.set_parent(child, Some(parent)).unwrap();
        w.spawn((Ears { on: true }, Transform(Pose::IDENTITY)));
        let parent = w.spawn((posed(x(10.0), Quat::IDENTITY, one),));
        let child = w.spawn((Emitter { shot: 0 }, posed(x(-1.0), Quat::IDENTITY, one)));
        to(w, child, parent);
        let stretched = w.spawn((posed(Vec3::ZERO, Quat::IDENTITY, Vec3::new(2.0, 1.0, 1.0)),));
        let turn = Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), std::f32::consts::FRAC_PI_4);
        let turned = w.spawn((posed(x(1.0), turn, one),));
        let leaf = w.spawn((Emitter { shot: 1 }, posed(x(1.0), Quat::IDENTITY, one)));
        to(w, turned, stretched);
        to(w, leaf, turned);
        let under = w.spawn((posed(x(3.0), Quat::IDENTITY, one),));
        let bare = w.spawn((Ears { on: false },));
        let last = w.spawn((Emitter { shot: 2 }, posed(x(1.0), Quat::IDENTITY, one)));
        to(w, bare, under);
        to(w, last, bare);
        let far = w.spawn((posed(x(65_536.0), Quat::IDENTITY, one),));
        let back = w.spawn((posed(x(-65_536.0), Quat::IDENTITY, one),));
        let near = w.spawn((
            Emitter { shot: 3 },
            posed(x(1.0 / 1024.0), Quat::IDENTITY, one),
        ));
        to(w, back, far);
        to(w, near, back);
    }

    fn tick(w: &mut World, _: &Input, _args: &NestArgs) {
        if w.tick().0 != 1 {
            return;
        }
        let sources: Vec<Entity> = w.query::<&Emitter>().iter().map(|(e, _)| e).collect();
        let parent = w.parent(sources[0]).unwrap();
        w.require_mut::<Transform>(parent).0.translation.x = 20.0;
        for source in sources {
            let shot = audio::play(w, BEEP);
            #[cfg(debug_assertions)]
            if let Some(seed) = [AudioFault::CueAtLocal, AudioFault::CueBottomUp]
                .get((_args.seed as usize).wrapping_sub(1))
            {
                drop(shot.at_seeded(source, *seed));
                continue;
            }
            drop(shot.at(source));
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Ears>(w, |_, ears, out| {
            if ears.on {
                out.look(Listener);
            }
        });
    }
}

fn nested(seed: u8) -> Check {
    // Stated before the run: no chain changes after its cue, and each cue is placed
    // where the step put its source after the tick, bit for bit: the first at x = 19
    // and the last at x = 1/1024.
    let mut sim = Sim::new::<Nest>(NestArgs { seed }, 1, Identity::default()).map_err(text)?;
    let mut host = Host::new(&sim, mixer(None));
    for _ in 0..8 {
        host.advance(&mut sim, 1)?;
    }
    let places: Vec<(Entity, Option<Vec3>)> = host
        .made
        .iter()
        .filter_map(|c| match c.kind {
            AudioKind::Play { key, play } => Some((key.source?, play.place)),
            _ => None,
        })
        .collect();
    ensure!(places.len() == 4, "the nest's cues were {places:?}");
    let world = sim.world();
    for (n, (source, place)) in places.iter().enumerate() {
        let pose = world.get::<WorldPose>(*source).map(|p| p.0.translation);
        let (Some(place), Some(pose)) = (place, pose) else {
            return Err(format!("cue {n} was placed {place:?}, its source {pose:?}"));
        };
        let bits = |v: &Vec3| [v.x, v.y, v.z].map(f32::to_bits);
        ensure!(
            bits(place) == bits(&pose),
            "cue {n} was placed at {place:?}, its source at {pose:?} in the world"
        );
    }
    let ends = [places[0].1, places[3].1];
    let at = [19.0, 1.0 / 1024.0].map(|x| Some(Vec3::new(x, 0.0, 0.0)));
    ensure!(
        ends == at,
        "the moved parent's child and the far leaf were placed at {ends:?}"
    );
    let r = host.render(&sim)?;
    let (left, right) = (peak(&r.samples, 0, 1..7, 0), peak(&r.samples, 0, 1..7, 1));
    ensure!(
        right > 4.0 * left,
        "sources right of the listener were heard {left} left and {right} right"
    );
    Ok(())
}

#[test]
fn a_one_shot_is_placed_where_its_source_is_in_the_world() {
    nested(0).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_one_shot_placed_by_its_local_transform_is_refused() {
    refused(nested(1), "cue 0 was placed at");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_one_shot_carried_up_from_its_source_is_refused() {
    refused(nested(2), "cue 3 was placed at Vec3 { x: 0.0");
}

// 6. No click.

/// The largest step between two samples after a voice's onset.
fn largest_step(heard: &[f32], from_frame: usize) -> f32 {
    let left: Vec<f32> = heard.chunks(2).map(|f| f[0]).skip(from_frame).collect();
    left.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

fn no_click(seed: Option<AudioFault>) -> Check {
    let args = HumArgs {
        sound: LEVEL,
        fade: 20,
        change: 1_000,
        ..HumArgs::default()
    };
    let mut sim = Sim::new::<Hum>(args, 1, Identity::default()).map_err(text)?;
    let mut host = Host::new(&sim, mixer(seed));
    for _ in 0..40 {
        host.advance(&mut sim, 1)?;
        host.render(&sim)?;
    }
    // Stated before the run: a level of one half falling to zero over six ticks steps
    // by 0.5 / 4,800 a sample; no step is more than twice that. The fade in at the
    // onset is `edges.rs`'s to check.
    let bound = 2.0 * 0.5 / (6 * TICK) as f32;
    let step = largest_step(&host.heard, (5 * TICK + FADE) as usize);
    ensure!(step <= bound, "a sample steps by {step}, past {bound}");
    let end = host.heard[(26 * TICK * 2) as usize];
    let held = host.heard[(19 * TICK * 2) as usize];
    ensure!(
        end == 0.0 && held == 0.5,
        "the voice was at {held} before its fade and {end} after"
    );
    Ok(())
}

#[test]
fn a_voice_whose_gain_falls_over_six_ticks_does_not_click() {
    no_click(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_gain_applied_per_tick_is_refused() {
    refused(no_click(Some(AudioFault::GainPerTick)), "a sample steps by");
}

// 7. One result everywhere.

fn one_result(seed: Option<AudioFault>) -> Check {
    let audio = stream::sounds();
    let mut whole = match seed {
        #[cfg(debug_assertions)]
        Some(seed) => Mixer::seeded(stream::RATE, &audio, seed),
        _ => Mixer::new(stream::RATE, &audio),
    };
    whole.push(&stream::batch()).map_err(text)?;
    let mut rendered = Rendered::default();
    let ticks = Tick(0)..Tick(stream::TICKS);
    whole
        .render(ticks, stream::HZ, &mut rendered)
        .map_err(text)?;
    let digest = rendered.digest();
    ensure!(
        digest == PINNED_DIGEST,
        "the stream's digest is {digest:#018x}, not the pinned {PINNED_DIGEST:#018x}"
    );
    let loud = rendered.master().iter().filter(|l| !l.silent).count();
    ensure!(loud > 100, "only {loud} ticks of the stream sound");
    let mut by_tick = Mixer::new(stream::RATE, &audio);
    by_tick.push(&stream::batch()).map_err(text)?;
    let (mut samples, mut out) = (Vec::new(), Rendered::default());
    for t in 0..stream::TICKS {
        let rendered = by_tick.render(Tick(t)..Tick(t + 1), stream::HZ, &mut out);
        rendered.map_err(text)?;
        samples.extend(&out.samples);
    }
    ensure!(
        same_bits(&samples, &rendered.samples),
        "rendered tick by tick, the stream differs from one render of it"
    );
    Ok(())
}

#[test]
fn the_digest_of_two_seconds_is_pinned() {
    assert_eq!(
        stream::digest(),
        PINNED_DIGEST,
        "{:#018x}",
        stream::digest()
    );
    one_result(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_summing_in_another_order_is_refused() {
    refused(
        one_result(Some(AudioFault::ReverseOrder)),
        "the stream's digest is",
    );
}

/// At 44.1 kHz and 144 ticks a second a tick is 306.25 samples: its start is
/// rounded down, and one render and a render tick by tick still agree.
#[test]
fn a_tick_rate_that_does_not_divide_the_rate_renders_alike() {
    let (rate, hz, ticks) = (44_100, 144, 288);
    let batch = || {
        let at_start = |c: AudioCommand| AudioCommand { offset: 0, ..c };
        let commands = stream::commands().into_iter().map(at_start);
        Stream::begin(1, Tick(0), rate, hz).batch(commands)
    };
    let mut whole = Mixer::new(rate, &stream::sounds());
    whole.push(&batch()).unwrap();
    let mut out = Rendered::default();
    whole.render(Tick(0)..Tick(ticks), hz, &mut out).unwrap();
    assert_eq!(out.samples.len(), 2 * 88_200);
    let mut by_tick = Mixer::new(rate, &stream::sounds());
    by_tick.push(&batch()).unwrap();
    let (mut samples, mut each) = (Vec::new(), Rendered::default());
    for t in 0..ticks {
        by_tick.render(Tick(t)..Tick(t + 1), hz, &mut each).unwrap();
        samples.extend(&each.samples);
    }
    assert!(same_bits(&samples, &out.samples));
}

#[test]
fn a_command_for_a_sound_not_registered_is_refused_when_pushed() {
    let mut batch = stream::batch();
    if let AudioKind::Play { play, .. } = &mut batch.commands[2].kind {
        play.sound = SoundId::named("missing");
    }
    let mut mixer = Mixer::new(stream::RATE, &stream::sounds());
    let refused = mixer.push(&batch).unwrap_err();
    // The command is named, by its sequence and its tick, and so is the sound.
    let said = refused.to_string();
    assert!(
        said.starts_with("the command at sequence 2, for tick "),
        "{said}"
    );
    assert!(
        said.contains("is not registered: add it with `Audio::sound`"),
        "{said}"
    );
    let mut out = Rendered::default();
    let nothing = mixer.render(Tick(0)..Tick(1), stream::HZ, &mut out);
    assert!(nothing.is_err(), "a refused batch began its history");
}

// 9. The stream round-trips, and malformed bytes are refused.

/// One command of every kind. The match has no wildcard, so a new kind does not
/// compile until it is here.
fn every_kind() -> Batch {
    let mut batch = stream::batch();
    let commands = &mut batch.commands;
    let mut seen = [false; 9];
    for c in commands.iter() {
        let i = match c.kind {
            AudioKind::Play { .. } => 0,
            AudioKind::Start { .. } => 1,
            AudioKind::Change { .. } => 2,
            AudioKind::Stop { .. } => 3,
            AudioKind::Rebuild => 4,
            AudioKind::BusGain { .. } => 5,
            AudioKind::Listener { .. } => 6,
            AudioKind::Silence => 7,
            AudioKind::History => 8,
        };
        seen[i] = true;
    }
    assert!(
        seen.iter().all(|s| *s),
        "the fixed stream lacks a kind: {seen:?}"
    );
    let source = Some(Entity {
        index: 3,
        generation: 2,
    });
    if let AudioKind::Play { key, .. } = &mut commands[2].kind {
        key.source = source;
    }
    for curve in every_curve() {
        let voice = VoiceState {
            sound: SoundId::named("sine"),
            bus: BusId::MASTER,
            gain: Track {
                curve,
                ..Track::constant(0.5)
            },
            pitch: Track::constant(1.0),
            place: None,
        };
        let key = VoiceKey::Instance(9);
        commands.push(AudioCommand::at(Tick(3), AudioKind::Change { key, voice }));
    }
    batch
}

/// Every curve. The match has no wildcard, so a new curve does not compile until it
/// is here.
fn every_curve() -> [Curve; 5] {
    let all = [
        Curve::Linear,
        Curve::EaseIn,
        Curve::EaseOut,
        Curve::EaseInOut,
        Curve::Step,
    ];
    for curve in all {
        match curve {
            Curve::Linear | Curve::EaseIn | Curve::EaseOut | Curve::EaseInOut | Curve::Step => {}
        }
    }
    all
}

fn round_trip(seed: Option<AudioFault>) -> Check {
    let decode = |bytes: &[u8]| match seed {
        #[cfg(debug_assertions)]
        Some(seed) => decode_seeded(bytes, seed),
        _ => decode(bytes),
    };
    let batch = every_kind();
    let bytes = encode(&batch);
    ensure!(
        decode(&bytes).as_ref() == Ok(&batch),
        "the stream does not decode to itself"
    );
    let empty = Batch {
        commands: Vec::new(),
        ..batch.clone()
    };
    ensure!(
        encode(&empty) != bytes,
        "an empty stream encodes as this one"
    );
    for end in 0..bytes.len() {
        ensure!(
            decode(&bytes[..end]).is_err(),
            "the stream cut at byte {end} decodes"
        );
    }
    let mut longer = bytes.clone();
    longer.push(0);
    ensure!(
        decode(&longer).is_err(),
        "a stream with a byte after it decodes"
    );
    let mut bad = bytes.clone();
    bad[0] ^= 0xff;
    ensure!(decode(&bad).is_err(), "a stream of another version decodes");
    // The first command's kind follows the header, its tick and its offset.
    let mut kind = bytes.clone();
    kind[encode(&empty).len() + 12] = 0xee;
    ensure!(
        decode(&kind).is_err(),
        "a command of an unknown kind decodes"
    );
    let nan = AudioCommand::at(
        Tick(0),
        AudioKind::Listener {
            position: Vec3::new(f32::NAN, 0.0, 0.0),
            rotation: exact_game_core::math::Quat::IDENTITY,
        },
    );
    let one = |command| Batch {
        commands: vec![command],
        ..empty.clone()
    };
    ensure!(
        decode(&encode(&one(nan))).is_err(),
        "a position that is not a number decodes"
    );
    let late = AudioCommand {
        offset: TICK as u32,
        ..AudioCommand::at(Tick(7), AudioKind::Silence)
    };
    ensure!(
        decode(&encode(&one(late))).is_err(),
        "an offset of {TICK} in a tick of {TICK} samples decodes"
    );
    Ok(())
}

#[test]
fn the_stream_round_trips_and_malformed_bytes_are_refused() {
    round_trip(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_decoder_that_accepts_trailing_bytes_is_refused() {
    refused(
        round_trip(Some(AudioFault::AcceptTrailing)),
        "a stream with a byte after it decodes",
    );
}
