//! The stream's bytes: what crosses to an audio thread or a worker. A version; the
//! batch's history, sample rate, tick rate and first sequence; a count; then each
//! command's tick, offset, kind and fields, in the canonical encoding. Decoding
//! refuses a number that is not finite and an offset past its tick's length.

use crate::command::tick_length;
use crate::{AudioCommand, AudioKind, Batch, BusId, Fault, Gain, Play, VoiceKey, VoiceState};
use exact_game_core::data::{Data, DecodeError, Reader, Writer};
use exact_game_core::math::{Quat, Vec3};
use exact_game_core::{CueKey, Curve, Tick, Track};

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
    read(bytes, None)
}

#[doc(hidden)]
#[cfg(debug_assertions)]
pub fn decode_seeded(bytes: &[u8], seed: Fault) -> Result<Batch, DecodeError> {
    read(bytes, Some(seed))
}

fn read(bytes: &[u8], seed: Option<Fault>) -> Result<Batch, DecodeError> {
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
    let mut commands = Vec::new();
    for _ in 0..n {
        let (at, position) = (Tick::decode(&mut r)?, r.position());
        let offset = r.u32()?;
        if offset as u128 >= tick_length(at, rate, hz) && seed != Some(Fault::AcceptAnyOffset) {
            let what = "an offset within its tick";
            return Err(DecodeError::Invalid { at: position, what });
        }
        let kind = read_kind(&mut r)?;
        commands.push(AudioCommand { at, offset, kind });
    }
    if seed != Some(Fault::AcceptTrailing) {
        r.finish()?;
    }
    Ok(Batch {
        history,
        rate,
        hz,
        first,
        commands,
    })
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

fn read_kind(r: &mut Reader) -> Result<AudioKind, DecodeError> {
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
            voice: read_voice_state(r)?,
        },
        2 => AudioKind::Change {
            key: VoiceKey::decode(r)?,
            voice: read_voice_state(r)?,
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

fn read_voice_state(r: &mut Reader) -> Result<VoiceState, DecodeError> {
    let (sound, bus) = (Data::decode(r)?, Data::decode(r)?);
    let (gain, pitch) = (read_track(r)?, read_track(r)?);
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
    w.u8(match track.curve {
        Curve::Linear => 0,
        Curve::EaseIn => 1,
        Curve::EaseOut => 2,
        Curve::EaseInOut => 3,
        Curve::Step => 4,
    });
}

fn read_track(r: &mut Reader) -> Result<Track<f32>, DecodeError> {
    let value = finite(r.f32()?, r)?;
    let target = finite(r.f32()?, r)?;
    let (start, ticks) = (Tick::decode(r)?, r.u32()?);
    let (at, what) = (r.position(), "a curve");
    let byte = r.u8()? as usize;
    let curve = *CURVES.get(byte).ok_or(DecodeError::Invalid { at, what })?;
    Ok(Track {
        value,
        target,
        start,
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
