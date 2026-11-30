use crate::queue::{price, Applied, Price, LIGHT};
use crate::schema::SCHEMA;
use exact_collection::Engine;
#[cfg(target_arch = "wasm32")]
use exact_collection_api::{decode, Cut, Key, Span, Ticket};
use exact_collection_api::{
    decode_structure, encode, ApplyReply, Batch, Descriptor, Record, Refusal, Size, Value, Wire,
};
use exact_store_api::{Batch as StoreBatch, Refusal as StoreRefusal, Store};
use std::cell::Cell;

pub(crate) const RESUME: u8 = 0;
pub(crate) const LOOKUP: u8 = 1;
pub(crate) const APPLY: u8 = 2;
#[cfg(target_arch = "wasm32")]
pub(crate) const COVERAGE: u8 = 4;
#[cfg(target_arch = "wasm32")]
pub(crate) const BEGIN_PAGE: u8 = 5;
#[cfg(target_arch = "wasm32")]
pub(crate) const CANCEL_PAGE: u8 = 6;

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
        self.apply_with_schema(&SCHEMA, grant, bytes, light_only, uncertain)
    }

    fn apply_with_schema(
        &mut self,
        schema: &Descriptor<'_>,
        grant: u64,
        bytes: &[u8],
        light_only: bool,
        uncertain: &mut bool,
    ) -> Applied<Answer> {
        let encode_reply = |reply| encode(schema, &reply).map_err(|_| "encode the apply reply");
        let refuse = |error| Applied::Answer {
            reply: encode_reply(ApplyReply::Refused(error)),
            packet: None,
        };
        let invalid = || Applied::Answer {
            reply: Err("supply a valid collection batch"),
            packet: None,
        };
        let Ok(input) = decode_structure::<Batch>(bytes) else {
            return invalid();
        };
        let mut source = self.0.source_grant(grant);
        if input.validate(schema).is_err() {
            return match source.repeated_head(input.source, input.seq) {
                Ok(Some(head)) => Applied::Answer {
                    reply: encode_reply(ApplyReply::Repeated(head)),
                    packet: None,
                },
                _ => invalid(),
            };
        }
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
    pub(crate) fn coverage(&self, mut bytes: &[u8]) -> Answer {
        let malformed = |_| "supply a collection, prefix, cut and side";
        let collection = u32::read(&mut bytes).map_err(malformed)?;
        let prefix = Key::read(&mut bytes).map_err(malformed)?;
        let cut = Cut::read(&mut bytes).map_err(malformed)?;
        let before = bool::read(&mut bytes).map_err(malformed)?;
        if !bytes.is_empty() {
            return Err("remove trailing coverage bytes");
        }
        let coverage = self
            .0
            .coverage(collection, &prefix, &cut, before)
            .map_err(|error| error.remedy())?;
        let mut reply = Vec::new();
        coverage.write(&mut reply).map_err(|_| "encode coverage")?;
        Ok(reply)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn begin_page(&mut self, grant: u64, mut bytes: &[u8]) -> Answer {
        let malformed = |_| "supply a collection and span";
        let collection = u32::read(&mut bytes).map_err(malformed)?;
        let span = Span::read(&mut bytes).map_err(malformed)?;
        if !bytes.is_empty() {
            return Err("remove trailing span bytes");
        }
        let ticket = self
            .0
            .source_grant(grant)
            .begin_page(collection, span)
            .map_err(|error| error.remedy())?;
        encode(&SCHEMA, &ticket).map_err(|_| "encode the page ticket")
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn cancel_page(&mut self, grant: u64, bytes: &[u8]) -> Result<(), &'static str> {
        let ticket = decode::<Ticket>(&SCHEMA, bytes).map_err(|_| "supply a page ticket")?;
        self.0
            .source_grant(grant)
            .cancel_page(&ticket)
            .map_err(|error| error.remedy())
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn engine(&mut self) -> &mut Engine<'static, S> {
        &mut self.0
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
