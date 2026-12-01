//! Check 8: the mixer's work. Rendering allocates nothing after its first render of a
//! given size into each of its two buffers, mixing visits the sounds that play and no
//! other slot, the command builder inspects the looks that changed and no other row,
//! and the time to render 64 voices is reported.
//!
//! Allocations are counted by this binary's allocator, per thread, so tests that run
//! beside each other do not count each other's.

#[macro_use]
mod common;

use common::*;
use exact_game_audio::Fault as AudioFault;
use exact_game_audio::*;
use exact_game_core::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

fn count() {
    // A thread being torn down has no counter; nothing it allocates is counted.
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: every call is passed to the system allocator unchanged; counting touches a
// thread-local integer and allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller's contract for `alloc` is the system allocator's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from the system allocator, with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: as for `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        // SAFETY: `ptr` came from the system allocator, with this layout.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn allocations() -> u64 {
    ALLOCATIONS.with(Cell::get)
}

/// `n` voices of every kind of source, started at tick 0, with changes, bus gains,
/// listener moves and one-shots that start and end within the counted renders.
fn busy(n: u32) -> Vec<AudioCommand> {
    let sounds = [BEEP, DRONE, LEVEL];
    let mut made = Vec::new();
    for i in 0..n {
        let voice = VoiceState {
            sound: sounds[i as usize % 3],
            bus: if i % 2 == 0 { MUSIC } else { EFFECTS },
            gain: Track::constant(0.01),
            pitch: Track {
                value: 1.0,
                target: 1.5,
                start: Tick(10),
                phase: Default::default(),
                ticks: 20,
                curve: Curve::EaseIn,
            },
            place: Some(exact_game_core::math::Vec3::new(i as f32, 0.0, -1.0)),
        };
        let key = VoiceKey::Instance(i as u64);
        made.push(AudioCommand::at(Tick(0), AudioKind::Start { key, voice }));
        let louder = VoiceState {
            gain: Track::constant(0.02),
            ..voice
        };
        made.push(AudioCommand::at(
            Tick(20 + i as u64 % 10),
            AudioKind::Change { key, voice: louder },
        ));
    }
    for tick in [12, 30, 44] {
        let key = CueKey {
            tick: Tick(tick),
            kind: PLAY.id,
            source: None,
            n: 0,
        };
        let play = Play {
            sound: BEEP,
            bus: EFFECTS,
            gain: Gain::new(0.1),
            pitch: Pitch::UNITY,
            place: None,
        };
        made.push(AudioCommand::at(Tick(tick), AudioKind::Play { key, play }));
        made.push(AudioCommand::at(
            Tick(tick),
            AudioKind::BusGain {
                bus: MUSIC,
                gain: Gain::new(0.5 + tick as f32 / 100.0),
            },
        ));
        made.push(AudioCommand::at(
            Tick(tick + 1),
            AudioKind::Listener {
                position: exact_game_core::math::Vec3::new(tick as f32, 0.0, 0.0),
                rotation: exact_game_core::math::Quat::IDENTITY,
            },
        ));
    }
    made
}

fn allocates_nothing(seed: Option<AudioFault>) -> Check {
    let (mut mixer, mut stream) = begun(seed);
    mixer.push(&stream.batch(busy(64))).map_err(text)?;
    // A caller that keeps one render while it asks for the next hands the mixer two
    // buffers, and the mixer has its own: each is rendered into once before the
    // counted renders.
    let (mut a, mut b) = (Rendered::default(), Rendered::default());
    for t in 0..3 {
        let out = if t % 2 == 0 { &mut a } else { &mut b };
        mixer.render(Tick(t)..Tick(t + 1), HZ, out).map_err(text)?;
    }
    let (mut onsets, mut dropped, mut frames) = (0, 0, 0);
    let before = allocations();
    for t in 3..60 {
        let out = if t % 2 == 0 { &mut a } else { &mut b };
        mixer.render(Tick(t)..Tick(t + 1), HZ, out).map_err(text)?;
        let first = out.first;
        let one = |s: &&Span| matches!(s.key, SoundKey::OneShot(_)) && s.onset >= first;
        onsets += out.sounds.iter().filter(one).count();
        (dropped, frames) = (dropped + out.dropped.len(), frames + out.samples.len() / 2);
    }
    let made = allocations() - before;
    ensure!(
        made == 0,
        "57 renders after the first into each buffer allocated {made} times"
    );
    ensure!(
        onsets == 3 && dropped == 0 && frames as u64 == 57 * TICK,
        "the counted renders began {onsets} one-shots, dropped {dropped} and made {frames} frames"
    );
    Ok(())
}

#[test]
fn rendering_allocates_nothing_after_its_first_render() {
    allocates_nothing(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_render_that_allocates_is_refused() {
    refused(
        allocates_nothing(Some(AudioFault::AllocatePerRender)),
        "57 renders after the first into each buffer allocated",
    );
}

/// The law, stated before the run: a render of `t` ticks with `n` sounds playing
/// throughout visits exactly `n` × 800 × `t` voice frames, whatever the mixer's
/// slots, at 8 and 64 voices.
#[cfg(debug_assertions)]
fn mixing_follows_what_plays(seed: Option<AudioFault>) -> Check {
    for n in [8, 64] {
        let (mut mixer, mut stream) = begun(seed);
        let starts = busy(n);
        let starts = starts
            .into_iter()
            .filter(|c| matches!(c.kind, AudioKind::Start { .. }));
        mixer.push(&stream.batch(starts)).map_err(text)?;
        let before = mixer.frames_mixed();
        rendered(&mut mixer, 0..4)?;
        let mixed = mixer.frames_mixed() - before;
        let bound = n as u64 * TICK * 4;
        ensure!(
            mixed == bound,
            "{n} voices over 4 ticks mixed {mixed} frames, not {bound}"
        );
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn mixing_visits_the_sounds_that_play_at_8_and_64_voices() {
    mixing_follows_what_plays(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_mixer_that_visits_every_slot_is_refused() {
    refused(
        mixing_follows_what_plays(Some(AudioFault::MixIdleSlots)),
        "8 voices over 4 ticks mixed",
    );
}

/// The segments 4 ticks are mixed in: a tick's 800 frames, 256 at a time.
#[cfg(debug_assertions)]
const SEGMENTS: u64 = 4 * TICK.div_ceil(256);

/// The law, stated before the run: the mixer that plays filters asks a sound whether
/// it has one once a segment, never once a frame, so `n` unfiltered voices over 4
/// ticks are asked `n` × 16 times, and a filtered voice beside them adds its 16
/// askings and its 800 × 4 frames filtered; the mixer that plays none
/// (`Mixer::plain`) asks nothing. At 8 and 64 voices. What is counted is the asking
/// itself: nothing but `Hearing::poles` says whether a sound has a filter.
#[cfg(debug_assertions)]
fn dry_sound_reads_no_filter(seed: Option<AudioFault>) -> Check {
    let hiss = Source::Noise(Noise {
        seconds: 1.0,
        envelope: Envelope::default(),
    });
    let audio = sounds()
        .sound("hiss", hiss)
        .filter("hiss", Filter::low_pass(500.0));
    let starts = |n| {
        let starts = busy(n).into_iter();
        starts.filter(|c| matches!(c.kind, AudioKind::Start { .. }))
    };
    for n in [8, 64] {
        let mut mixer = mixer_of(RATE, &audio, seed);
        let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
        mixer.push(&stream.batch(starts(n))).map_err(text)?;
        let before = mixer.filter_reads();
        rendered(&mut mixer, 0..4)?;
        let dry = mixer.filter_reads() - before;
        let hiss = VoiceState {
            sound: SoundId::named("hiss"),
            bus: MUSIC,
            gain: Track::constant(0.01),
            pitch: Track::constant(1.0),
            place: None,
        };
        let start = AudioKind::Start {
            key: VoiceKey::Instance(1_000),
            voice: hiss,
        };
        mixer
            .push(&stream.batch([AudioCommand::at(Tick(4), start)]))
            .map_err(text)?;
        let before = mixer.filter_reads();
        rendered(&mut mixer, 4..8)?;
        let wet = mixer.filter_reads() - before;
        let asked = n as u64 * SEGMENTS;
        ensure!(
            (dry, wet) == (asked, asked + SEGMENTS + TICK * 4),
            "{n} unfiltered voices over 4 ticks read a filter {dry} times, and with one \
             filtered voice {wet} times, not {asked} and {}",
            asked + SEGMENTS + TICK * 4
        );
        // The mixer that links no filter, on the same voices.
        let mut plain = Mixer::plain(RATE, &sounds());
        let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
        plain.push(&stream.batch(starts(n))).map_err(text)?;
        let before = (plain.filter_reads(), plain.frames_mixed());
        rendered(&mut plain, 0..4)?;
        let (read, mixed) = (
            plain.filter_reads() - before.0,
            plain.frames_mixed() - before.1,
        );
        ensure!(
            (read, mixed) == (0, n as u64 * TICK * 4),
            "the plain mixer read a filter {read} times over {mixed} frames of {n} voices"
        );
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_filter_is_asked_for_once_a_segment_at_8_and_64_voices() {
    dry_sound_reads_no_filter(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_filter_asked_for_at_every_sample_is_refused() {
    refused(
        dry_sound_reads_no_filter(Some(AudioFault::FilterPerSample)),
        "8 unfiltered voices over 4 ticks read a filter 25600 times",
    );
}

/// The law, stated before the run: with `n` instance voices of which one changes at
/// each present, the command builder inspects `n` rows at the first present and one
/// at each after, and makes as many commands, at 8 and 64 voices.
#[cfg(debug_assertions)]
fn commands_follow_change(seed: Option<AudioFault>) -> Check {
    for n in [8, 64] {
        let args = HumArgs {
            instances: n,
            spawn: 1_000,
            ..HumArgs::default()
        };
        let mut sim = Sim::new::<Hum>(args, 1, Identity::default()).map_err(text)?;
        let mut host = Host::new(&sim, Mixer::new(RATE, &sounds()));
        host.seed = seed;
        host.advance(&mut sim, 1)?;
        let (made, inspected) = (host.made.len(), host.inspected);
        ensure!(
            (made, inspected) == (n as usize, n as u64),
            "the first present inspected {inspected} rows and made {made} commands for {n} voices"
        );
        for _ in 0..10 {
            let (before, seen) = (host.made.len(), host.inspected);
            host.advance(&mut sim, 1)?;
            let (made, inspected) = (host.made.len() - before, host.inspected - seen);
            ensure!(
                (made, inspected) == (1, 1),
                "a present that changed one of {n} voices inspected {inspected} rows and made \
                 {made} commands"
            );
        }
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn voice_commands_follow_the_looks_that_changed_at_8_and_64_voices() {
    commands_follow_change(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_restating_every_voice_is_refused() {
    refused(
        commands_follow_change(Some(AudioFault::RestateVoices)),
        "the first present inspected 16 rows and made 16 commands for 8 voices",
    );
}

/// A listener at x = 5, a posed entity with no look whose transform is taken off at
/// tick 6, and the world's scope's instances, none of which changes.
#[cfg(debug_assertions)]
struct Crowd;

#[cfg(debug_assertions)]
impl Game for Crowd {
    type Args = Chorus;

    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_audio::list())
            .list(common::list())
    }

    fn setup(w: &mut World, _: &Chorus) {
        let at = |x| {
            Transform(math::Pose {
                translation: math::Vec3::new(x, 0.0, 0.0),
                ..math::Pose::IDENTITY
            })
        };
        w.spawn((Ears { on: true }, at(5.0)));
        w.spawn((Emitter { shot: 0 }, at(-3.0)));
    }

    fn tick(w: &mut World, _: &Input, _: &Chorus) {
        if w.tick().0 == 6 {
            let other = w.query::<&Emitter>().iter().map(|(e, _)| e).next();
            if let Some(e) = other {
                w.remove::<Transform>(e);
            }
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Ears>(w, |_, _, out| {
            out.look(Listener);
        });
        p.global(|out| {
            for i in 0..out.resource::<Chorus>(w).instances {
                out.instance(&i).look(Voice::new(DRONE).bus(MUSIC));
            }
        });
    }
}

/// The law, stated before the run: with `n` looks and a listener, a take in which
/// one pose not the listener's was taken off reads one pose row, and a take in
/// which no pose was marked reads none, at 8 and 64 looks.
#[cfg(debug_assertions)]
fn poses_follow_change(seed: Option<AudioFault>) -> Check {
    for n in [8, 64] {
        let args = Chorus { instances: n };
        let mut sim = Sim::new::<Crowd>(args, 1, Identity::default()).map_err(text)?;
        sim.edit(|w| w.insert_resource(args));
        let mut host = Host::new(&sim, Mixer::new(RATE, &sounds()));
        host.seed = seed;
        host.advance(&mut sim, 6)?;
        for (what, rows) in [("took one pose off", 1), ("marked no pose", 0)] {
            let before = host.poses_read;
            host.advance(&mut sim, 1)?;
            let read = host.poses_read - before;
            ensure!(
                read == rows,
                "a take that {what} read {read} pose rows at {n} looks"
            );
        }
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_pose_taken_off_reads_the_marked_rows_at_8_and_64_looks() {
    poses_follow_change(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_listener_searched_for_among_every_look_is_refused() {
    refused(
        poses_follow_change(Some(AudioFault::ListenerByScan)),
        "a take that took one pose off read 10 pose rows at 8 looks",
    );
}

/// Reported, with no bar: the time to render one second of 64 voices at 48 kHz.
#[test]
fn the_time_to_render_64_voices_is_reported() {
    let (mut mixer, mut stream) = begun(None);
    let starts = busy(64)
        .into_iter()
        .filter(|c| matches!(c.kind, AudioKind::Start { .. }));
    mixer.push(&stream.batch(starts)).unwrap();
    let mut out = Rendered::default();
    mixer.render(Tick(0)..Tick(1), HZ, &mut out).unwrap();
    let started = std::time::Instant::now();
    mixer.render(Tick(1)..Tick(61), HZ, &mut out).unwrap();
    let took = started.elapsed();
    let profile = if cfg!(debug_assertions) {
        "development"
    } else {
        "release"
    };
    println!("64 voices at 48 kHz: {took:?} for one second of audio ({profile} build)");
}
