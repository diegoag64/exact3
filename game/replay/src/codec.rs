use crate::{
    capsule::{digest, error, FrameData},
    Capsule, Error, Frame, Header, Record,
};
use exact_game_core::{Identity, Player, Sim, Tick};
use exact_game_data::{self as data, Reader, Writer};
use std::collections::BTreeMap;
#[cfg(test)]
use std::{cell::Cell, rc::Rc};

pub(crate) const MAGIC: &[u8; 8] = b"EX3CAP04";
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
    #[cfg(test)]
    pub fault: crate::Fault,
    #[cfg(test)]
    pub folds: Option<Rc<Cell<u64>>>,
    #[cfg(test)]
    pub stop_after_folds: Option<u64>,
}
pub(crate) fn parts(source: &[u8]) -> Result<Vec<Part>, Error> {
    parts_with(source, &CodecOptions::default())
}
fn parts_with(source: &[u8], _options: &CodecOptions) -> Result<Vec<Part>, Error> {
    let mut r = Reader::new(source);
    if r.take(8).map_err(error)? != MAGIC {
        return Err(error(
            "unknown capsule format; use a reader for this version",
        ));
    }
    let mut out = vec![];
    while !r.is_empty() {
        let offset = r.position();
        let tag = r.u16().map_err(error)?;
        let required = r.bool().map_err(error)?;
        let bytes = r.bytes().map_err(error)?.to_vec();
        if tag == 255 {
            if !r.is_empty() && !crate::fault!(_options, TrailingParts) {
                return Err(error("bytes after the end record; remove the suffix"));
            }
            if !required
                || (data::decode::<u64>(&bytes).map_err(error)? != digest(&source[..offset])
                    && !crate::fault!(_options, IgnoreDigest))
            {
                return Err(error("capsule end digest differs; repair its bytes"));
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
        for bytes in self.checkpoints.values() {
            out.push(Part {
                tag: 30,
                required: false,
                bytes: bytes.clone(),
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
    /// Refuses missing facts, reordered or duplicated frames, broken chains and
    /// trailing bytes. Unknown optional parts remain covered by the end digest.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        Self::decode_with(bytes, CodecOptions::default())
    }
    pub(crate) fn decode_with(bytes: &[u8], _options: CodecOptions) -> Result<Self, Error> {
        let all = parts_with(bytes, &_options)?;
        if all.last().map(|p| p.tag) != Some(255) && !crate::fault!(_options, TrailingParts) {
            return Err(error("missing end record"));
        }
        let mut headers = BTreeMap::new();
        let (mut records, mut checkpoints, mut starting_save) =
            (Vec::<Record>::new(), BTreeMap::new(), None);
        let mut chain_seen = true;
        for p in all {
            let tag = p.tag;
            match tag {
                1..=11 | 13 if records.is_empty() => {
                    if !p.required || headers.insert(tag, p.bytes).is_some() {
                        return Err(error("duplicate or optional header fact"));
                    }
                }
                12 if starting_save.is_none() && records.is_empty() && p.required => {
                    starting_save = Some(p.bytes)
                }
                20 if p.required => {
                    records.push(Record {
                        tick: data::decode(&p.bytes).map_err(error)?,
                        frames: vec![],
                        hash: None,
                        emitted: None,
                        chain: 0,
                    });
                    chain_seen = false;
                }
                21..=25 | 256..=511 if p.required && !chain_seen => {
                    let r = records
                        .last_mut()
                        .ok_or_else(|| error("a frame needs its tick first"))?;
                    let tick = r.tick;
                    let payload = if matches!(tag, 21 | 22 | 256..=511) {
                        Some(data::decode::<FrameData>(&p.bytes).map_err(error)?)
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
                            r.hash = Some(data::decode(&p.bytes).map_err(error)?)
                        }
                        24 if r.emitted.is_none() => {
                            r.emitted = Some(data::decode(&p.bytes).map_err(error)?)
                        }
                        25 => {
                            r.chain = data::decode(&p.bytes).map_err(error)?;
                            chain_seen = true;
                        }
                        256..=511 => r.frames.push(Frame::Player {
                            tick,
                            ordinal: payload.as_ref().unwrap().0,
                            player: Player((tag - 256) as u8),
                            events: payload.unwrap().1,
                        }),
                        _ => return Err(error("duplicate tick fact")),
                    }
                }
                30 if !p.required => {
                    let tick = Sim::inspect(&p.bytes).map_err(error)?.tick;
                    if checkpoints.insert(tick, p.bytes).is_some() {
                        return Err(error("duplicate saved checkpoint"));
                    }
                }
                255 => {}
                _ if p.required || matches!(tag, 1..=13 | 20..=25 | 30 | 255..=511) => {
                    return Err(error(format!(
                        "unknown required or misplaced part {tag}; use the matching reader"
                    )))
                }
                _ => {}
            }
        }
        let mut take = |tag| {
            headers
                .remove(&tag)
                .ok_or_else(|| error(format!("missing header part {tag}")))
        };
        let header = Header {
            identity: data::decode::<Identity>(&take(1)?).map_err(error)?,
            schema: take(2)?,
            input_shapes: take(3)?,
            tick_rate: data::decode(&take(4)?).map_err(error)?,
            seed: data::decode(&take(5)?).map_err(error)?,
            chance: data::decode(&take(6)?).map_err(error)?,
            initial_arguments: take(7)?,
            start_tick: data::decode::<Tick>(&take(8)?).map_err(error)?,
            end_tick: data::decode(&take(9)?).map_err(error)?,
            hash_every: data::decode(&take(10)?).map_err(error)?,
            checkpoint_every: data::decode(&take(11)?).map_err(error)?,
            chain_version: data::decode(&take(13)?).map_err(error)?,
        };
        let capsule = Self {
            #[cfg(test)]
            fault: crate::Fault::None,
            header,
            starting_save,
            records,
            checkpoints,
            original: Some(bytes.to_vec()),
        };
        capsule.validate(&_options)?;
        Ok(capsule)
    }
}
