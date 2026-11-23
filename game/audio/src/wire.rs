//! The stream's bytes: what crosses to an audio thread or a worker. A version; the
//! batch's history, sample rate, tick rate and first sequence; a count; then each
//! command's tick, offset, kind and fields, in the canonical encoding. Decoding
//! refuses a number that is not finite and an offset past its tick's length.

use crate::command::tick_length;
use crate::{AudioCommand, AudioKind, Batch, BusId, Fault, Gain, Play, VoiceKey, VoiceState};
use exact_game_core::data::{Data, DecodeError, Reader, Writer};
use exact_game_core::math::{Quat, Vec3};
use exact_game_core::{CueKey, Curve, Phase, Tick, Track};

const VERSION: u32 = 1;

/// A batch's canonical bytes.
pub fn encode(batch: &Batch) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(VERSION);
    w.u64(batch.history);
    w.u32(batch.rate);
    w.u32(batch.hz);
    w.u64(batch.first);
    w.len(batch.commands.len());
    for command in &batch.commands {
        command.at.encode(&mut w);
        w.u32(command.offset);
        kind(&command.kind, &mut w);
    }
    w.into_bytes()
}

/// A batch from exactly these bytes, refusing any that are not one.
pub fn decode(bytes: &[u8]) -> Result<Batch, DecodeError> {
    let mut batch = Batch::default();
    decode_into(bytes, &mut batch).map(|_| batch)
}

/// As [`decode`], into a batch whose commands' room is kept: decoding allocates only
/// when a batch holds more commands than any before it. A refused batch is cleared.
pub fn decode_into(bytes: &[u8], batch: &mut Batch) -> Result<(), DecodeError> {
    read(bytes, batch, None).inspect_err(|_| batch.commands.clear())
}

#[doc(hidden)]
#[cfg(debug_assertions)]
pub fn decode_seeded(bytes: &[u8], seed: Fault) -> Result<Batch, DecodeError> {
    let mut batch = Batch::default();
    read(bytes, &mut batch, Some(seed)).map(|_| batch)
}

fn read(bytes: &[u8], batch: &mut Batch, seed: Option<Fault>) -> Result<(), DecodeError> {
    batch.commands.clear();
    let mut r = Reader::new(bytes);
    if r.u32()? != VERSION {
        let what = "an audio stream of version 1";
        return Err(DecodeError::Invalid { at: 0, what });
    }
    let (history, at) = (r.u64()?, r.position());
    let (rate, hz, first) = (r.u32()?, r.u32()?, r.u64()?);
    if rate == 0 || hz == 0 || hz > rate {
        let what = "a sample rate above zero and a tick rate from one to it";
        return Err(DecodeError::Invalid { at, what });
    }
    let n = r.count()?;
    let commands = &mut batch.commands;
    for _ in 0..n {
        let (at, position) = (Tick::decode(&mut r)?, r.position());
        let offset = r.u32()?;
        if offset as u128 >= tick_length(at, rate, hz) && seed != Some(Fault::AcceptAnyOffset) {
            let what = "an offset within its tick";
            return Err(DecodeError::Invalid { at: position, what });
        }
        let kind = read_kind(&mut r, seed)?;
        commands.push(AudioCommand { at, offset, kind });
    }
    if seed != Some(Fault::AcceptTrailing) {
        r.finish()?;
    }
    (batch.history, batch.rate, batch.hz, batch.first) = (history, rate, hz, first);
    Ok(())
}

fn kind(kind: &AudioKind, w: &mut Writer) {
    match kind {
        AudioKind::Play { key, play } => {
            w.u8(0);
            key.encode(w);
            play.encode(w);
        }
        AudioKind::Start { key, voice } | AudioKind::Change { key, voice } => {
            let change = matches!(kind, AudioKind::Change { .. });
            w.u8(1 + change as u8);
            key.encode(w);
            voice_state(voice, w);
        }
        AudioKind::Stop { key } => {
            w.u8(3);
            key.encode(w);
        }
        AudioKind::Rebuild => w.u8(4),
        AudioKind::BusGain { bus, gain } => {
            w.u8(5);
            bus.encode(w);
            gain.encode(w);
        }
        AudioKind::Listener { position, rotation } => {
            w.u8(6);
            position.encode(w);
            rotation.encode(w);
        }
        AudioKind::Silence => w.u8(7),
        AudioKind::History => w.u8(8),
    }
}

fn read_kind(r: &mut Reader, seed: Option<Fault>) -> Result<AudioKind, DecodeError> {
    let at = r.position();
    Ok(match r.u8()? {
        0 => {
            let key = CueKey::decode(r)?;
            let play = Play::decode(r)?;
            play.place.map(|p| finite_vec(p, r)).transpose()?;
            AudioKind::Play { key, play }
        }
        1 => AudioKind::Start {
            key: VoiceKey::decode(r)?,
            voice: read_voice_state(r, seed)?,
        },
        2 => AudioKind::Change {
            key: VoiceKey::decode(r)?,
            voice: read_voice_state(r, seed)?,
        },
        3 => AudioKind::Stop {
            key: VoiceKey::decode(r)?,
        },
        4 => AudioKind::Rebuild,
        5 => AudioKind::BusGain {
            bus: BusId::decode(r)?,
            gain: Gain::decode(r)?,
        },
        6 => {
            let position = finite_vec(Vec3::decode(r)?, r)?;
            let rotation = Quat::decode(r)?;
            let all = [rotation.x, rotation.y, rotation.z, rotation.w];
            all.iter().try_for_each(|x| finite(*x, r).map(drop))?;
            AudioKind::Listener { position, rotation }
        }
        7 => AudioKind::Silence,
        8 => AudioKind::History,
        _ => {
            let what = "a kind of audio command";
            return Err(DecodeError::Invalid { at, what });
        }
    })
}

fn voice_state(voice: &VoiceState, w: &mut Writer) {
    voice.sound.encode(w);
    voice.bus.encode(w);
    track(&voice.gain, w);
    track(&voice.pitch, w);
    voice.place.encode(w);
}

fn read_voice_state(r: &mut Reader, seed: Option<Fault>) -> Result<VoiceState, DecodeError> {
    let (sound, bus) = (Data::decode(r)?, Data::decode(r)?);
    let (gain, pitch) = (read_track(r, seed)?, read_track(r, seed)?);
    let place = Option::<Vec3>::decode(r)?;
    place.map(|p| finite_vec(p, r)).transpose()?;
    Ok(VoiceState {
        sound,
        bus,
        gain,
        pitch,
        place,
    })
}

/// Curves by their byte. Encoding matches every curve, so a new one does not compile
/// until it has a byte here.
const CURVES: [Curve; 5] = {
    use Curve::*;
    [Linear, EaseIn, EaseOut, EaseInOut, Step]
};

fn track(track: &Track<f32>, w: &mut Writer) {
    w.f32(track.value);
    w.f32(track.target);
    track.start.encode(w);
    w.u32(track.ticks);
    let curve = match track.curve {
        Curve::Linear => 0,
        Curve::EaseIn => 1,
        Curve::EaseOut => 2,
        Curve::EaseInOut => 3,
        Curve::Step => 4,
    };
    w.u8(curve | u8::from(track.phase != Phase::ZERO) << 7);
    if track.phase != Phase::ZERO {
        w.u16(track.phase.bits());
    }
}

fn read_track(r: &mut Reader, seed: Option<Fault>) -> Result<Track<f32>, DecodeError> {
    let value = finite(r.f32()?, r)?;
    let target = finite(r.f32()?, r)?;
    let (start, ticks) = (Tick::decode(r)?, r.u32()?);
    let (at, what) = (r.position(), "a curve");
    let byte = r.u8()?;
    let curve = *CURVES
        .get(usize::from(byte & 0x7f))
        .ok_or(DecodeError::Invalid { at, what })?;
    let phase = if byte & 0x80 == 0 {
        Phase::ZERO
    } else {
        let at = r.position();
        let bits = r.u16()?;
        if bits == 0 && seed != Some(Fault::AcceptZeroPhase) {
            let what = "a nonzero fractional track phase; encode zero phase in the 21-byte form";
            return Err(DecodeError::Invalid { at, what });
        }
        Phase::from_bits(bits)
    };
    Ok(Track {
        value,
        target,
        start,
        phase,
        ticks,
        curve,
    })
}

fn finite(x: f32, r: &Reader) -> Result<f32, DecodeError> {
    let (at, what) = (r.position(), "a finite number");
    let found = x.is_finite().then_some(x);
    found.ok_or(DecodeError::Invalid { at, what })
}

fn finite_vec(v: Vec3, r: &Reader) -> Result<Vec3, DecodeError> {
    [v.x, v.y, v.z]
        .iter()
        .try_for_each(|x| finite(*x, r).map(drop))?;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phase_extends_only_a_fractional_track() {
        let mut value = Track {
            value: 2.0,
            target: 6.0,
            start: Tick(10),
            phase: Phase::ZERO,
            ticks: 4,
            curve: Curve::EaseOut,
        };
        let mut whole = Writer::new();
        track(&value, &mut whole);
        assert_eq!(whole.as_bytes().len(), 21);

        value.phase = Phase::from_bits(0x5a5a);
        let mut fractional = Writer::new();
        track(&value, &mut fractional);
        assert_eq!(fractional.as_bytes().len(), 23);
        let mut reader = Reader::new(fractional.as_bytes());
        assert_eq!(read_track(&mut reader, None).unwrap(), value);
        reader.finish().unwrap();
    }

    #[test]
    fn the_zero_phase_track_has_one_pinned_twenty_one_byte_encoding() {
        let value = Track {
            value: 2.0,
            target: 6.0,
            start: Tick(10),
            phase: Phase::ZERO,
            ticks: 4,
            curve: Curve::EaseOut,
        };
        let mut encoded = Writer::new();
        track(&value, &mut encoded);
        assert_eq!(
            encoded.as_bytes(),
            &[
                0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0xc0, 0x40, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x02,
            ]
        );
    }

    #[test]
    fn the_extended_form_refuses_a_zero_phase() {
        let mut bytes = vec![
            0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0xc0, 0x40, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x82,
        ];
        bytes.extend([0, 0]);
        let error = read_track(&mut Reader::new(&bytes), None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("nonzero fractional track phase"), "{error}");
        assert!(error.contains("21-byte form"), "{error}");
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "extended zero phase was accepted")]
    fn seeded_extended_zero_phase_is_refused() {
        let mut bytes = vec![
            0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0xc0, 0x40, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x82,
        ];
        bytes.extend([0, 0]);
        assert!(
            read_track(&mut Reader::new(&bytes), Some(Fault::AcceptZeroPhase)).is_err(),
            "extended zero phase was accepted"
        );
    }
}
