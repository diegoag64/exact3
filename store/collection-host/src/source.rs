use crate::queue::{price, Applied, Price, LIGHT};
use exact_collection::Engine;
use exact_collection_api::{
    decode, encode, ApplyReply, Batch, Collection, Descriptor, Field, Holding, Projection, Refusal,
    Scalar, Size, Source, Value, Wire,
};
use exact_store_api::{
    Batch as StoreBatch, Durability, Range, Refusal as StoreRefusal, Space, Store,
};

pub(crate) const RESUME: u8 = 0;
pub(crate) const LOOKUP: u8 = 1;
pub(crate) const APPLY: u8 = 2;

pub(crate) static SCHEMA: Descriptor<'static> = Descriptor {
    sources: &[Source {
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

pub(crate) fn read(store: &mut impl Store, op: u8, mut bytes: &[u8]) -> Answer {
    let engine = Engine::new(&SCHEMA, Capped::new(store))
        .map_err(|_| "correct the collection descriptor")?;
    let id = u32::read(&mut bytes).map_err(|_| "supply a source or collection ID")?;
    match op {
        RESUME if bytes.is_empty() => {
            let resume = engine.resume(id).map_err(|error| error.remedy())?;
            encode(&SCHEMA, &resume).map_err(|_| "encode the resume reply")
        }
        LOOKUP => {
            let key = Vec::<Value>::read(&mut bytes).map_err(|_| "supply a collection key")?;
            if !bytes.is_empty() {
                return Err("remove trailing lookup bytes");
            }
            let row = engine.lookup(id, &key).map_err(|error| error.remedy())?;
            let mut reply = Vec::new();
            row.write(&mut reply)
                .map_err(|_| "encode the lookup reply")?;
            Ok(reply)
        }
        _ => Err("supply a source read"),
    }
}

pub(crate) fn apply(
    store: &mut impl Store,
    bytes: &[u8],
    light_only: bool,
    uncertain: &mut bool,
) -> Applied<Answer> {
    let encode_reply = |reply| encode(&SCHEMA, &reply).map_err(|_| "encode the apply reply");
    let refuse = |error| Applied::Answer {
        reply: encode_reply(ApplyReply::Refused(error)),
        packet: None,
    };
    if *uncertain {
        return refuse(Refusal::LostAuthority);
    }
    let result = (|| {
        let input: Batch = decode(&SCHEMA, bytes).map_err(|_| "supply a valid collection batch")?;
        let mut engine = Engine::new(&SCHEMA, Capped::new(store))
            .map_err(|_| "correct the collection descriptor")?;
        if light_only {
            match engine.fits_packet(&input, LIGHT) {
                Ok(true) => {}
                Ok(false) => return Ok(Applied::Deferred),
                Err(Refusal::Busy) => {
                    return Ok(Applied::Busy(encode_reply(ApplyReply::Refused(
                        Refusal::Busy,
                    ))))
                }
                Err(error) => return Ok(refuse(error)),
            }
        }
        let reply = engine.apply(&input);
        let capped = engine.into_store();
        Ok(match reply {
            ApplyReply::Refused(Refusal::Busy) => Applied::Busy(encode_reply(reply)),
            ApplyReply::Refused(Refusal::HostFailure) => {
                *uncertain = true;
                refuse(Refusal::HostFailure)
            }
            _ => match capped.over {
                Some(over) => refuse(Refusal::OversizeBatch(over)),
                None => Applied::Answer {
                    reply: encode_reply(reply),
                    packet: capped.packet,
                },
            },
        })
    })();
    result.unwrap_or_else(|error| Applied::Answer {
        reply: Err(error),
        packet: None,
    })
}

pub(crate) fn batch_price(batch: &StoreBatch) -> Result<Price, crate::queue::Over> {
    price(
        batch
            .entries()
            .map(|(key, value)| (key.len(), value.map_or(0, <[u8]>::len))),
    )
}

struct Capped<'a, S> {
    inner: &'a mut S,
    packet: Option<usize>,
    over: Option<Size>,
}

impl<'a, S> Capped<'a, S> {
    fn new(inner: &'a mut S) -> Self {
        Self {
            inner,
            packet: None,
            over: None,
        }
    }
}

impl<S: Store> Store for Capped<'_, S> {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, StoreRefusal> {
        self.inner.get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Vec<u8>>>, StoreRefusal> {
        self.inner.get_many(keys)
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), StoreRefusal> {
        self.inner.range(range, visit)
    }

    fn commit(&mut self, batch: &StoreBatch, durability: Durability) -> Result<(), StoreRefusal> {
        let priced = match batch_price(batch) {
            Ok(priced) => priced,
            Err(over) => {
                self.over = Some(Size {
                    actual: over.actual as u64,
                    limit: over.limit as u64,
                });
                return Err(StoreRefusal::BatchOutOfBounds);
            }
        };
        self.inner.commit(batch, durability)?;
        self.packet = Some(priced.packet);
        Ok(())
    }

    fn maintain(&mut self) -> Result<bool, StoreRefusal> {
        Ok(false)
    }

    fn space(&self) -> Result<Space, StoreRefusal> {
        self.inner.space()
    }
}

#[cfg(test)]
#[path = "../tests/native/source.rs"]
mod tests;
