//! What a host on another thread needs of the audio crate: a mixer whose ticks a
//! clock can stretch and shrink (`Mixer::shift`), batches decoded into kept room
//! (`decode_into`), and a game's sounds as bytes (`Audio::encode`, `Audio::decode`).
mod common;

use common::*;
use exact_game_audio::Fault as AudioFault;
use exact_game_audio::*;
use exact_game_core::{CueKey, Tick};
use std::panic::{catch_unwind, AssertUnwindSafe};

fn shot(tick: u64) -> AudioCommand {
    let key = CueKey {
        tick: Tick(tick),
        kind: PLAY.id,
        source: None,
        n: 0,
    };
    let play = Play {
        sound: BEEP,
        bus: BusId::MASTER,
        gain: Gain::UNITY,
        pitch: Pitch::UNITY,
        place: None,
    };
    AudioCommand::at(Tick(tick), AudioKind::Play { key, play })
}

/// A held tick starts nothing until it begins, and a shrunk one makes nothing late.
fn shifted(seed: Option<AudioFault>) -> Check {
    let (mut mixer, mut stream) = begun(seed);
    let drone = VoiceState {
        sound: DRONE,
        bus: MUSIC,
        gain: exact_game_core::Track::constant(0.5),
        pitch: exact_game_core::Track::constant(1.0),
        place: None,
    };
    let start = AudioKind::Start {
        key: VoiceKey::Instance(1),
        voice: drone,
    };
    let commands = [AudioCommand::at(Tick(0), start), shot(2), shot(3)];
    mixer.push(&stream.batch(commands)).map_err(text)?;
    rendered(&mut mixer, 0..2)?;
    mixer.shift(100).map_err(text)?;
    let held = rendered(&mut mixer, 2..3)?;
    ensure!(
        held.samples.len() == 2 * (TICK as usize + 100),
        "a stretched tick is longer"
    );
    let beep = held
        .sounds
        .iter()
        .find(|s| s.sound == BEEP)
        .ok_or("the beep starts")?;
    ensure!(
        beep.onset == 2 * TICK + 100,
        "a held tick starts nothing: {}",
        beep.onset
    );
    ensure!(
        held.samples[..200].iter().any(|x| *x != 0.0),
        "what plays continues while held"
    );
    mixer.shift(-300).map_err(text)?;
    let shrunk = rendered(&mut mixer, 3..4)?;
    ensure!(
        shrunk.samples.len() == 2 * (TICK as usize - 300),
        "a shrunk tick is shorter"
    );
    ensure!(
        shrunk.late.is_empty(),
        "a shrunk tick makes nothing late: {:?}",
        shrunk.late
    );
    let refused = mixer.shift(-(TICK as i64)).map_err(text);
    ensure!(
        refused.is_err_and(|e| e.contains("a frame at least")),
        "a tick keeps a frame"
    );
    Ok(())
}

#[test]
fn a_shift_holds_and_shrinks_ticks_and_makes_nothing_late() {
    shifted(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_late_by_instant_is_refused() {
    refused(
        shifted(Some(AudioFault::LateByInstant)),
        "makes nothing late",
    );
}

/// A shift checks the history before any arithmetic; an empty render never moves the
/// cursor back; a command for a tick already rendered is late when it is taken and
/// starts at the next render's first frame, whatever shifts follow.
fn shift_edges(seed: Option<AudioFault>) -> Check {
    let unwound = |r: std::thread::Result<Check>| r.unwrap_or_else(|_| Err("it panicked".into()));
    let mut fresh = mixer(seed);
    unwound(catch_unwind(AssertUnwindSafe(|| {
        ensure!(
            fresh.shift(0).is_err(),
            "a shift before a history is refused"
        );
        Ok(())
    })))?;
    let (mut mixer, mut stream) = begun(seed);
    rendered(&mut mixer, 0..1)?;
    mixer.shift(-1).map_err(text)?;
    unwound(catch_unwind(AssertUnwindSafe(|| {
        rendered(&mut mixer, 1..1).map(drop)
    })))?;
    let next = rendered(&mut mixer, 1..2)?;
    ensure!(
        next.first == TICK && next.samples.len() == 2 * (TICK as usize - 1),
        "an empty render leaves the cursor where it was: {} frames from {}",
        next.samples.len() / 2,
        next.first
    );
    mixer.shift(TICK as i64).map_err(text)?;
    let late = AudioCommand {
        offset: 400,
        ..shot(1)
    };
    mixer.push(&stream.batch([late])).map_err(text)?;
    mixer.shift(100).map_err(text)?;
    let out = rendered(&mut mixer, 2..3)?;
    let beep = out.sounds.iter().find(|s| s.sound == BEEP);
    ensure!(
        beep.is_some_and(|b| b.onset == out.first) && out.late.len() == 1,
        "a command for a tick rendered starts at the next render's first frame, late: \
         {beep:?} from {}, {:?}",
        out.first,
        out.late
    );
    ensure!(
        out.late[0].by == TICK - 400,
        "late by its tick's frames: {:?}",
        out.late
    );
    Ok(())
}

#[test]
fn a_shift_cannot_panic_or_hide_lateness() {
    shift_edges(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unchecked_shift_is_refused() {
    refused(shift_edges(Some(AudioFault::ShiftUnchecked)), "it panicked");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_late_command_following_a_shift_is_refused() {
    refused(
        shift_edges(Some(AudioFault::LateFollowsShift)),
        "starts at the next render's first frame",
    );
}

#[test]
fn a_batch_decodes_into_the_room_it_kept_and_a_refused_one_is_cleared() {
    let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
    let bytes = encode(&stream.batch([shot(0), shot(1)]));
    let mut batch = Batch::default();
    decode_into(&bytes, &mut batch).unwrap();
    let room = (batch.commands.as_ptr(), batch.commands.capacity());
    let again = encode(&stream.batch([shot(2), shot(3)]));
    decode_into(&again, &mut batch).unwrap();
    assert_eq!((batch.commands.as_ptr(), batch.commands.capacity()), room);
    assert_eq!((batch.first, batch.commands.len()), (3, 2));
    assert!(decode_into(&again[..again.len() - 1], &mut batch).is_err());
    assert!(batch.commands.is_empty() && batch.commands.capacity() == room.1);
}

#[test]
fn sounds_cross_as_bytes_and_bad_bytes_are_refused_not_panicked() {
    for audio in [sounds(), common::stream::sounds()] {
        let bytes = audio.encode();
        assert_eq!(Audio::decode(&bytes).unwrap().encode(), bytes);
    }
    // Two buses named `music`, and no sounds.
    let mut doubled = vec![2, 0, 0, 0];
    for _ in 0..2 {
        doubled.extend(5u32.to_le_bytes());
        doubled.extend(b"music");
    }
    doubled.extend([0; 4]);
    let refused = Audio::decode(&doubled).map(drop).unwrap_err();
    assert!(
        refused.to_string()
            == format!(
                "the bus {:#018x} is registered twice",
                BusId::named("music").0
            ),
        "{refused}"
    );
    let loud = Source::Noise(Noise {
        seconds: 1.0,
        envelope: Envelope::default(),
    });
    let mut bad = Audio::new().sound("hiss", loud).encode();
    let at = bad.len() - 8;
    bad[at..at + 4].copy_from_slice(&2.0f32.to_le_bytes());
    let refused = Audio::decode(&bad).map(drop).unwrap_err();
    assert!(
        refused.to_string().contains("its sustain from 0 to 1"),
        "{refused}"
    );
}

/// A refused command is named: by its sequence and its tick, then why. A delivery
/// build carries the refusal as its code and arguments, the inner one nested, and a
/// page reads the sentence from the sidecar.
fn named(seed: Option<AudioFault>) -> Check {
    let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
    let history = AudioCommand::at(Tick(5), AudioKind::History);
    let mut batch = stream.batch([]);
    batch.commands = vec![history, history];
    let mut mixer = mixer_of(RATE, &sounds(), seed);
    let refused = mixer
        .push(&batch)
        .expect_err("a second `History` is refused");
    let said = refused.to_string();
    ensure!(
        said.starts_with("the command at sequence 1, for tick 5, is refused: a `History`"),
        "the refused command is named: {said}"
    );
    let codes = (refused.code(), &refused.data().arguments[2]);
    let inner = exact_game_core::data::refusal::Argument::Nested(Box::new(
        exact_game_core::data::refusal::Refusal {
            code: "E0459",
            arguments: vec![],
        },
    ));
    ensure!(codes == ("E0457", &inner), "as data: {codes:?}");
    Ok(())
}

#[test]
fn a_refused_command_is_named() {
    named(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unnamed_command_is_refused() {
    refused(
        named(Some(AudioFault::CommandUnnamed)),
        "the refused command is named",
    );
}

#[test]
fn negative_shift_keeps_command_order_and_split_render_equal() {
    let at_offset = |tick: u64, offset: u32, n: u32| {
        let mut cmd = shot(tick);
        cmd.offset = offset;
        if let AudioKind::Play { key, .. } = &mut cmd.kind {
            key.n = n;
        }
        cmd
    };

    // Case 1: shift(-700) with A=(Tick(0), 400) and B=(Tick(1), 0).
    let make = || {
        let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
        let mut mixer = Mixer::new(RATE, &sounds());
        let batch = stream.batch([at_offset(0, 400, 0), at_offset(1, 0, 1)]);
        mixer.push(&batch).unwrap();
        mixer.shift(-700).unwrap();
        mixer
    };
    let mut single_mixer = make();
    let mut single = Rendered::default();
    single_mixer
        .render(Tick(0)..Tick(2), HZ, &mut single)
        .unwrap();

    let mut split_mixer = make();
    let (mut r0, mut r1) = (Rendered::default(), Rendered::default());
    split_mixer.render(Tick(0)..Tick(1), HZ, &mut r0).unwrap();
    split_mixer.render(Tick(1)..Tick(2), HZ, &mut r1).unwrap();

    let mut split_samples = r0.samples.clone();
    split_samples.extend_from_slice(&r1.samples);
    assert_eq!(single.samples.len(), split_samples.len());
    assert!(
        single
            .samples
            .iter()
            .zip(&split_samples)
            .all(|(a, b)| a.to_bits() == b.to_bits()),
        "single and split renders produced different bits"
    );
    assert!(single.late.is_empty(), "single late: {:?}", single.late);
    assert!(r0.late.is_empty(), "split tick 0 late: {:?}", r0.late);
    assert!(r1.late.is_empty(), "split tick 1 late: {:?}", r1.late);
    let onsets: Vec<u64> = single.sounds.iter().map(|s| s.onset).collect();
    assert_eq!(onsets, [0, 100]);

    // Case 2: shift(-1) with A=(Tick(0), 799).
    let make_edge = || {
        let mut stream = Stream::begin(1, Tick(0), RATE, HZ);
        let mut mixer = Mixer::new(RATE, &sounds());
        mixer.push(&stream.batch([at_offset(0, 799, 0)])).unwrap();
        mixer.shift(-1).unwrap();
        mixer
    };
    let mut single_edge = make_edge();
    let mut one = Rendered::default();
    single_edge.render(Tick(0)..Tick(2), HZ, &mut one).unwrap();

    let mut split_edge = make_edge();
    let (mut p0, mut p1) = (Rendered::default(), Rendered::default());
    split_edge.render(Tick(0)..Tick(1), HZ, &mut p0).unwrap();
    split_edge.render(Tick(1)..Tick(2), HZ, &mut p1).unwrap();

    assert!(one.late.is_empty());
    assert!(p0.late.is_empty());
    assert!(p1.late.is_empty());
    assert_eq!(
        one.sounds.iter().map(|s| s.onset).collect::<Vec<_>>(),
        [798]
    );
    assert_eq!(p0.sounds.iter().map(|s| s.onset).collect::<Vec<_>>(), [798]);
}
