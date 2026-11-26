use crate::queue::{price, Applied, Price, LIGHT};
use exact_collection::Engine;
use exact_collection_api::{
    decode, encode, ApplyReply, Batch, Collection, Descriptor, Field, Holding, Projection, Refusal,
    Scalar, Size, Value, Wire,
};
use exact_store_api::{Batch as StoreBatch, Refusal as StoreRefusal, Store};
use std::cell::Cell;

pub(crate) const RESUME: u8 = 0;
pub(crate) const LOOKUP: u8 = 1;
pub(crate) const APPLY: u8 = 2;

pub(crate) static SCHEMA: Descriptor<'static> = Descriptor {
    sources: &[exact_collection_api::Source {
        id: 1,
        collections: &[1],
    }],
    collections: &[Collection {
        id: 1,
        holding: Holding::Windowed,
        shape: 1,
        version: 1,
        fields: &[
            Field {
                number: 1,
                scalar: Scalar::Unsigned,
                nullable: false,
            },
            Field {
                number: 2,
                scalar: Scalar::Bytes,
                nullable: false,
            },
        ],
        primary: &[1],
        order: &[Projection {
            field: 1,
            descending: false,
        }],
        prefix_len: 0,
    }],
};

pub(crate) type Answer = Result<Vec<u8>, &'static str>;

#[derive(Default)]
pub(crate) enum Commit {
    #[default]
    None,
    Accepted(usize),
    Oversize(Size),
}

pub(crate) trait SourceStore: Store {
    fn take_commit(&self) -> Commit;
}

pub(crate) struct Source<S: SourceStore>(Engine<'static, S>);

impl<S: SourceStore> Source<S> {
    pub(crate) fn open(store: S) -> Result<Self, &'static str> {
        Engine::new(&SCHEMA, store)
            .map(Self)
            .map_err(|_| "open the collection store and load its reclaim jobs")
    }

    pub(crate) fn read(&self, op: u8, mut bytes: &[u8]) -> Answer {
        let id = u32::read(&mut bytes).map_err(|_| "supply a source or collection ID")?;
        match op {
            RESUME if bytes.is_empty() => {
                let resume = self.0.resume(id).map_err(|error| error.remedy())?;
                encode(&SCHEMA, &resume).map_err(|_| "encode the resume reply")
            }
            LOOKUP => {
                let key = Vec::<Value>::read(&mut bytes).map_err(|_| "supply a collection key")?;
                if !bytes.is_empty() {
                    return Err("remove trailing lookup bytes");
                }
                let row = self.0.lookup(id, &key).map_err(|error| error.remedy())?;
                let mut reply = Vec::new();
                row.write(&mut reply)
                    .map_err(|_| "encode the lookup reply")?;
                Ok(reply)
            }
            _ => Err("supply a source read"),
        }
    }

    pub(crate) fn apply(
        &mut self,
        grant: u64,
        bytes: &[u8],
        light_only: bool,
        uncertain: &mut bool,
    ) -> Applied<Answer> {
        let encode_reply = |reply| encode(&SCHEMA, &reply).map_err(|_| "encode the apply reply");
        let refuse = |error| Applied::Answer {
            reply: encode_reply(ApplyReply::Refused(error)),
            packet: None,
        };
        let Ok(input) = decode::<Batch>(&SCHEMA, bytes) else {
            return Applied::Answer {
                reply: Err("supply a valid collection batch"),
                packet: None,
            };
        };
        let mut source = self.0.source_grant(grant);
        if light_only {
            match source.fits_packet(&input, LIGHT) {
                Ok(true) => {}
                Ok(false) => return Applied::Deferred,
                Err(Refusal::Busy) => {
                    return Applied::Busy(encode_reply(ApplyReply::Refused(Refusal::Busy)))
                }
                Err(error) => return refuse(error),
            }
        }
        let reply = source.apply(&input);
        let packet = match self.0.store().take_commit() {
            Commit::Oversize(over) => return refuse(Refusal::OversizeBatch(over)),
            Commit::Accepted(bytes) => Some(bytes),
            Commit::None => None,
        };
        match reply {
            ApplyReply::Refused(Refusal::Busy) => Applied::Busy(encode_reply(reply)),
            ApplyReply::Refused(Refusal::HostFailure) => {
                *uncertain = true;
                refuse(Refusal::HostFailure)
            }
            _ => Applied::Answer {
                reply: encode_reply(reply),
                packet,
            },
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn end_grant(&mut self, grant: u64) {
        self.0.end_grant(grant);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn reclaim(&mut self) -> (Result<bool, Refusal>, bool) {
        let more = self.0.reclaim();
        let committed = matches!(self.0.store().take_commit(), Commit::Accepted(_));
        (more, committed)
    }
}

pub(crate) fn batch_price(
    batch: &StoreBatch,
    commit: &Cell<Commit>,
) -> Result<Price, StoreRefusal> {
    let entries = batch.entries();
    price(entries.map(|(key, value)| (key.len(), value.map_or(0, <[u8]>::len)))).map_err(|over| {
        commit.set(Commit::Oversize(Size {
            actual: over.actual as u64,
            limit: over.limit as u64,
        }));
        StoreRefusal::BatchOutOfBounds
    })
}

#[cfg(test)]
#[path = "../tests/native/source.rs"]
mod tests;
