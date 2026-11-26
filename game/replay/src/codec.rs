use crate::{
    capsule::{digest, FrameData},
    cause, refusal, Capsule, Error, Frame, Header, Record,
};
use exact_game_core::{Identity, InputEvent, Player, Sim, Tick};
use exact_game_data::{self as data, Data, Reader, Writer};
#[cfg(test)]
use std::{cell::Cell, rc::Rc};

/// A value of the capsule's bytes that does not decode.
fn malformed(e: data::DecodeError) -> Error {
    refusal::malformed(cause::decode(e))
}

pub(crate) const MAGIC: &[u8; 8] = b"EX3CAP04";
/// The most bytes a capsule may hold: a larger one is refused before any of it is read.
/// Saved checkpoints are optional parts, so a recording keeps under it by saving fewer.
pub const MAX_CAPSULE_BYTES: usize = 16 << 20;
/// The fewest bytes an input event takes: its target tick, its player, its kind's tag and
/// the length of the shortest kind's payload. A test holds it to the declaration.
pub(crate) const LEAST_EVENT: usize = 17;
#[derive(Clone)]
pub(crate) struct Part {
    pub tag: u16,
    pub required: bool,
    pub bytes: Vec<u8>,
}
impl Part {
    pub(crate) fn write(&self, w: &mut Writer) {
        w.u16(self.tag);
        w.bool(self.required);
        w.bytes(&self.bytes);
    }
}
#[derive(Default)]
pub(crate) struct CodecOptions {
    #[cfg(all(test, debug_assertions))]
    pub checkpoint_work: Option<Rc<Cell<u64>>>,
    #[cfg(all(test, debug_assertions))]
    pub checkpoint_insertion: bool,
    #[cfg(test)]
    pub fault: crate::Fault,
    #[cfg(test)]
    pub folds: Option<Rc<Cell<u64>>>,
    #[cfg(test)]
    pub stop_after_folds: Option<u64>,
    /// The seed the malformed-capsule check refuses: a reader that trusts a count.
    #[cfg(debug_assertions)]
    pub trust_counts: bool,
}
pub(crate) fn parts(source: &[u8]) -> Result<Vec<Part>, Error> {
    parts_with(source, &CodecOptions::default())
}
fn parts_with(source: &[u8], _options: &CodecOptions) -> Result<Vec<Part>, Error> {
    if source.len() > MAX_CAPSULE_BYTES {
        return Err(refusal::capsule_size(source.len(), MAX_CAPSULE_BYTES));
    }
    let mut r = Reader::new(source);
    if r.take(8).map_err(malformed)? != MAGIC {
        return Err(refusal::format());
    }
    let mut out = vec![];
    while !r.is_empty() {
        let offset = r.position();
        let tag = r.u16().map_err(malformed)?;
        let required = r.bool().map_err(malformed)?;
        let bytes = r.bytes().map_err(malformed)?.to_vec();
        if tag == 255 {
            if !r.is_empty() && !crate::fault!(_options, TrailingParts) {
                return Err(refusal::suffix());
            }
            if !required
                || (data::decode::<u64>(&bytes).map_err(malformed)? != digest(&source[..offset])
                    && !crate::fault!(_options, IgnoreDigest))
            {
                return Err(refusal::end_digest());
            }
        }
        out.push(Part {
            tag,
            required,
            bytes,
        });
    }
    Ok(out)
}
/// A count read from the bytes, refused where the bytes left cannot hold that many values of
/// at least `least` bytes each, and at any count but zero where the values hold nothing.
pub(crate) fn count(r: &mut Reader<'_>, least: usize) -> Result<usize, Error> {
    let at = r.position();
    let count = r.u32().map_err(malformed)? as usize;
    let left = r.rest().len();
    if count > 0 && least == 0 {
        return Err(refusal::nothing_held(count, at));
    }
    if count > left / least.max(1) {
        return Err(refusal::count(count, at, left));
    }
    Ok(count)
}

/// A frame's ordinal and events, read as the derived `FrameData` is, with its count bounded
/// by the bytes left before any event is read.
pub(crate) fn frame_data(bytes: &[u8], _options: &CodecOptions) -> Result<FrameData, Error> {
    let mut r = Reader::new(bytes);
    let ordinal = r.u64().map_err(malformed)?;
    #[cfg(debug_assertions)]
    let count = if _options.trust_counts {
        r.u32().map_err(malformed)? as usize
    } else {
        count(&mut r, LEAST_EVENT)?
    };
    #[cfg(not(debug_assertions))]
    let count = count(&mut r, LEAST_EVENT)?;
    let mut events = Vec::with_capacity(count);
    for _ in 0..count {
        events.push(InputEvent::decode(&mut r).map_err(malformed)?);
    }
    r.finish().map_err(malformed)?;
    Ok(FrameData(ordinal, events))
}

impl Capsule {
    pub(crate) fn parts(&self) -> Vec<Part> {
        let h = &self.header;
        let headers = [
            data::encode(&h.identity),
            h.schema.clone(),
            h.input_shapes.clone(),
            data::encode(&h.tick_rate),
            data::encode(&h.seed),
            data::encode(&h.chance),
            h.initial_arguments.clone(),
            data::encode(&h.start_tick),
            data::encode(&h.end_tick),
            data::encode(&h.hash_every),
            data::encode(&h.checkpoint_every),
        ];
        let mut out: Vec<_> = headers
            .into_iter()
            .enumerate()
            .map(|(i, bytes)| Part {
                tag: i as u16 + 1,
                required: true,
                bytes,
            })
            .collect();
        if let Some(bytes) = &self.starting_save {
            out.push(Part {
                tag: 12,
                required: true,
                bytes: bytes.clone(),
            });
        }
        out.push(Part {
            tag: 13,
            required: true,
            bytes: data::encode(&h.chain_version),
        });
        for r in &self.records {
            out.push(Part {
                tag: 20,
                required: true,
                bytes: data::encode(&r.tick),
            });
            for f in &r.frames {
                out.push(Part {
                    tag: f.tag(),
                    required: true,
                    bytes: f.bytes(),
                });
            }
            for (tag, value) in [(23, r.hash), (24, r.emitted), (25, r.hash.map(|_| r.chain))] {
                if let Some(value) = value {
                    out.push(Part {
                        tag,
                        required: true,
                        bytes: data::encode(&value),
                    });
                }
            }
        }
        for (_, bytes) in &self.checkpoints {
            out.push(Part {
                tag: 30,
                required: false,
                bytes: bytes.clone(),
            });
        }
        if self.crashed && !crate::fault!(self, CrashUnmarked) {
            out.push(Part {
                tag: 41,
                required: true,
                bytes: vec![],
            });
        }
        if !self.pending.is_empty() {
            out.push(Part {
                tag: 40,
                required: false,
                bytes: data::encode(&FrameData(0, self.pending.clone())),
            });
        }
        out
    }
    pub fn encode(&self) -> Vec<u8> {
        if let Some(bytes) = &self.original {
            return bytes.clone();
        }
        let mut w = Writer::new();
        w.raw(MAGIC);
        for part in self.parts() {
            part.write(&mut w);
        }
        Part {
            tag: 255,
            required: true,
            bytes: data::encode(&digest(w.as_bytes())),
        }
        .write(&mut w);
        w.into_bytes()
    }
    /// The reader with its count check removed: the seed the malformed-capsule check refuses.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    #[allow(clippy::needless_update)]
    pub fn decode_trusting_counts(bytes: &[u8]) -> Result<Self, Error> {
        let options = CodecOptions {
            trust_counts: true,
            ..Default::default()
        };
        Self::decode_with(bytes, options)
    }
    /// Refuses missing facts, reordered or duplicated frames, broken chains and
    /// trailing bytes. Unknown optional parts remain covered by the end digest.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        Self::decode_with(bytes, CodecOptions::default())
    }
    pub(crate) fn decode_with(bytes: &[u8], _options: CodecOptions) -> Result<Self, Error> {
        let all = parts_with(bytes, &_options)?;
        if all.last().map(|p| p.tag) != Some(255) && !crate::fault!(_options, TrailingParts) {
            return Err(refusal::missing_end());
        }
        let mut headers: [Option<Vec<u8>>; 14] = Default::default();
        let (mut records, mut checkpoints, mut starting_save) =
            (Vec::<Record>::new(), Vec::<(Tick, Vec<u8>)>::new(), None);
        let (mut pending, mut crashed) = (None, false);
        let mut chain_seen = true;
        for p in all {
            let tag = p.tag;
            match tag {
                1..=11 | 13 if records.is_empty() => {
                    if !p.required || headers[tag as usize].replace(p.bytes).is_some() {
                        return Err(refusal::header_fact());
                    }
                }
                12 if starting_save.is_none() && records.is_empty() && p.required => {
                    starting_save = Some(p.bytes)
                }
                20 if p.required => {
                    records.push(Record {
                        tick: data::decode(&p.bytes).map_err(malformed)?,
                        frames: vec![],
                        hash: None,
                        emitted: None,
                        chain: 0,
                    });
                    chain_seen = false;
                }
                21..=25 | 256..=511 if p.required && !chain_seen => {
                    let r = records.last_mut().ok_or_else(refusal::frame_first)?;
                    let tick = r.tick;
                    let payload = if matches!(tag, 21 | 22 | 256..=511) {
                        Some(frame_data(&p.bytes, &_options)?)
                    } else {
                        None
                    };
                    match tag {
                        21 => r.frames.push(Frame::Arguments {
                            tick,
                            ordinal: payload.as_ref().unwrap().0,
                            events: payload.unwrap().1,
                        }),
                        22 => r.frames.push(Frame::Messages {
                            tick,
                            ordinal: payload.as_ref().unwrap().0,
                            events: payload.unwrap().1,
                        }),
                        23 if r.hash.is_none() => {
                            r.hash = Some(data::decode(&p.bytes).map_err(malformed)?)
                        }
                        24 if r.emitted.is_none() => {
                            r.emitted = Some(data::decode(&p.bytes).map_err(malformed)?)
                        }
                        25 => {
                            r.chain = data::decode(&p.bytes).map_err(malformed)?;
                            chain_seen = true;
                        }
                        256..=511 => r.frames.push(Frame::Player {
                            tick,
                            ordinal: payload.as_ref().unwrap().0,
                            player: Player((tag - 256) as u8),
                            events: payload.unwrap().1,
                        }),
                        _ => return Err(refusal::tick_fact()),
                    }
                }
                30 if !p.required => {
                    let tick = Sim::inspect(&p.bytes)
                        .map_err(|e| refusal::checkpoint(cause::load(e)))?
                        .tick;
                    #[cfg(all(test, debug_assertions))]
                    if _options.checkpoint_insertion {
                        let at = checkpoints.partition_point(|(t, _)| *t < tick);
                        if let Some(work) = &_options.checkpoint_work {
                            work.set(work.get() + (checkpoints.len() - at + 1) as u64);
                        }
                        checkpoints.insert(at, (tick, p.bytes));
                        continue;
                    }
                    #[cfg(all(test, debug_assertions))]
                    if let Some(work) = &_options.checkpoint_work {
                        work.set(work.get() + 1);
                    }
                    checkpoints.push((tick, p.bytes));
                }
                41 if p.required && p.bytes.is_empty() && !crashed => crashed = true,
                40 if !p.required && pending.is_none() && crashed => {
                    pending = Some(frame_data(&p.bytes, &_options)?.1)
                }
                255 => {}
                _ if p.required || matches!(tag, 1..=13 | 20..=25 | 30 | 40 | 41 | 255..=511) => {
                    return Err(refusal::unknown_part(tag))
                }
                _ => {}
            }
        }
        data::shared_sort_by(&mut checkpoints, |a, b| {
            #[cfg(all(test, debug_assertions))]
            if let Some(work) = &_options.checkpoint_work {
                work.set(work.get() + 1);
            }
            a.0.cmp(&b.0)
        });
        if checkpoints.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(refusal::duplicate_checkpoint());
        }
        let mut take = |tag: u16| {
            headers[tag as usize]
                .take()
                .ok_or_else(|| refusal::missing_header(tag))
        };
        let header = Header {
            identity: data::decode::<Identity>(&take(1)?).map_err(malformed)?,
            schema: take(2)?,
            input_shapes: take(3)?,
            tick_rate: data::decode(&take(4)?).map_err(malformed)?,
            seed: data::decode(&take(5)?).map_err(malformed)?,
            chance: data::decode(&take(6)?).map_err(malformed)?,
            initial_arguments: take(7)?,
            start_tick: data::decode::<Tick>(&take(8)?).map_err(malformed)?,
            end_tick: data::decode(&take(9)?).map_err(malformed)?,
            hash_every: data::decode(&take(10)?).map_err(malformed)?,
            checkpoint_every: data::decode(&take(11)?).map_err(malformed)?,
            chain_version: data::decode(&take(13)?).map_err(malformed)?,
        };
        let capsule = Self {
            #[cfg(test)]
            fault: crate::Fault::None,
            header,
            starting_save,
            records,
            checkpoints,
            original: Some(bytes.to_vec()),
            crashed,
            pending: pending.unwrap_or_default(),
        };
        capsule.validate(&_options)?;
        Ok(capsule)
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "../tests/codec/checkpoint_order.rs"]
mod checkpoint_order;

#[cfg(test)]
#[path = "../tests/codec/saved_input_gate.rs"]
mod saved_input_gate;
