use crate::{
    definite_refusal,
    storage::{order_key, primary_key, read_primary, PrimaryRecord, INITIAL_GENERATION},
};
use exact_collection_api::{
    Batch, Collection, Counts, Delta, DeltaEdit, Descriptor, Identity, Invalid, Position, Refusal,
    Row,
};
use exact_store_api::{Batch as StoreBatch, Operation, Store, ENTRY_HEADER_BYTES, MAX_BATCH_BYTES};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Writes {
    operations: Vec<Operation>,
    bytes: u64,
}

impl Writes {
    pub(crate) fn put(&mut self, key: Vec<u8>, value: Vec<u8>) {
        let bytes = key.len() + value.len();
        self.push(Operation::Put(key, value), bytes);
    }

    fn delete(&mut self, key: Vec<u8>) {
        let bytes = key.len();
        self.push(Operation::Delete(key), bytes);
    }

    fn push(&mut self, entry: Operation, bytes: usize) {
        self.bytes += (ENTRY_HEADER_BYTES + bytes) as u64;
        if self.bytes <= MAX_BATCH_BYTES as u64 {
            self.operations.push(entry);
        }
    }

    pub(crate) fn finish(self) -> Result<StoreBatch, Refusal> {
        if self.bytes > MAX_BATCH_BYTES as u64 {
            return Err(Refusal::OversizeBatch(exact_collection_api::Size {
                actual: self.bytes,
                limit: MAX_BATCH_BYTES as u64,
            }));
        }
        StoreBatch::new(self.operations).map_err(definite_refusal)
    }
}

struct Point<'a> {
    collection: &'a Collection<'a>,
    key: Vec<u8>,
    put: Option<(&'a Row, Position, Vec<u8>)>,
}

impl<'a> Point<'a> {
    fn new(collection: &'a Collection<'a>, edit: &'a DeltaEdit) -> Result<Self, Refusal> {
        let (key, put) = match edit {
            DeltaEdit::Put(row) => {
                let position = collection.position(row).map_err(|error| match error {
                    Invalid::Number => Refusal::WrongNumber,
                    _ => Refusal::WrongShape,
                })?;
                let key = primary_key(collection, &position.key)?;
                let order = order_key(collection, &position, INITIAL_GENERATION)?;
                (key, Some((row, position, order)))
            }
            DeltaEdit::Remove(key) => (primary_key(collection, key)?, None),
            DeltaEdit::Replace(_) => return Err(Refusal::AwaitingPages),
            DeltaEdit::Mark(_) => return Err(Refusal::AwaitingMarks),
        };
        Ok(Self {
            collection,
            key,
            put,
        })
    }
}

pub(crate) fn stage(
    schema: &Descriptor<'_>,
    store: &impl Store,
    input: &Batch,
    writes: &mut Writes,
) -> Result<Counts, Refusal> {
    let points = input
        .deltas
        .iter()
        .map(|Delta { collection, edit }| {
            let collection = schema
                .bound(input.source, *collection)
                .map_err(|_| Refusal::WrongCollection)?;
            Point::new(collection, edit)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut rows = gather(store, &points)?;
    let mut counts = Counts {
        inserted: 0,
        edited: 0,
        moved: 0,
        identical: 0,
        absent: 0,
    };

    for point in &points {
        let previous = rows
            .get_mut(point.key.as_slice())
            .expect("gathered primary");
        let old = previous.take();
        let old_order = old
            .as_ref()
            .map(|record| {
                order_key(point.collection, &record.position, record.generation)
                    .map_err(|_| Refusal::DamagedStore)
            })
            .transpose()?;
        let visible = old.as_ref().filter(|record| record.visible());
        if let Some((body, position, order)) = &point.put {
            match visible {
                None => counts.inserted += 1,
                Some(record) if record.position != *position => counts.moved += 1,
                Some(record) if &record.body != *body => counts.edited += 1,
                Some(_) => counts.identical += 1,
            }
            if old_order.as_ref() != Some(order) {
                if let Some(key) = old_order {
                    writes.delete(key);
                }
                writes.put(order.clone(), Vec::new());
            }
            let identity = old
                .map(|record| record.identity)
                .unwrap_or_else(|| Identity {
                    collection: point.collection.id,
                    key: position.key.clone(),
                });
            let record = PrimaryRecord {
                body: (*body).clone(),
                identity,
                position: position.clone(),
                generation: INITIAL_GENERATION,
                stamp: input.seq,
            };
            let encoded = record.encode().map_err(|error| match error {
                Invalid::Number => Refusal::WrongNumber,
                _ => Refusal::WrongShape,
            })?;
            writes.put(point.key.clone(), encoded);
            *previous = Some(record);
        } else {
            counts.absent += u32::from(visible.is_none());
            if let Some(key) = old_order {
                writes.delete(key);
                writes.delete(point.key.clone());
            }
        }
    }
    Ok(counts)
}

fn gather<'a>(
    store: &impl Store,
    points: &'a [Point<'_>],
) -> Result<BTreeMap<&'a [u8], Option<PrimaryRecord>>, Refusal> {
    let keys: BTreeMap<_, _> = points
        .iter()
        .map(|point| (point.key.as_slice(), point.collection))
        .collect();
    if keys.is_empty() {
        return Ok(BTreeMap::new());
    }
    let key_refs: Vec<_> = keys.keys().copied().collect();
    let values = store.get_many(&key_refs).map_err(definite_refusal)?;
    if values.len() != keys.len() {
        return Err(Refusal::DamagedStore);
    }
    keys.into_iter()
        .zip(values)
        .map(|((key, collection), value)| Ok((key, read_primary(collection, key, value)?)))
        .collect()
}
