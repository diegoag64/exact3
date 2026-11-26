use crate::{
    coverage, definite_refusal,
    reclaim::Jobs,
    storage::{order_key, primary_key, read_primary, PrimaryRecord},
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

    pub(crate) fn delete(&mut self, key: Vec<u8>) {
        let bytes = key.len();
        self.push(Operation::Delete(key), bytes);
    }

    fn push(&mut self, entry: Operation, bytes: usize) {
        self.bytes += (ENTRY_HEADER_BYTES + bytes) as u64;
        if self.bytes <= MAX_BATCH_BYTES as u64 {
            self.operations.push(entry);
        }
    }

    pub(crate) fn finish_light(self) -> Result<StoreBatch, Refusal> {
        let batch = self.finish()?;
        let actual = packet_bytes(&batch);
        if actual > 4096 {
            return Err(Refusal::OversizeBatch(exact_collection_api::Size {
                actual: actual as u64,
                limit: 4096,
            }));
        }
        Ok(batch)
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
    put: Option<(&'a Row, Position)>,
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
                (key, Some((row, position)))
            }
            DeltaEdit::Remove(key) => (primary_key(collection, key)?, None),
            DeltaEdit::Replace(_) => return Err(Refusal::AwaitingPages),
            DeltaEdit::Mark(_) => unreachable!("coverage is staged after point edits"),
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
    jobs: &Jobs,
    input: &Batch,
    writes: &mut Writes,
) -> Result<Counts, Refusal> {
    let points = points(schema, input)?;
    stage_points(store, jobs, input.seq, &points, writes)
}

fn points<'a>(schema: &'a Descriptor<'_>, input: &'a Batch) -> Result<Vec<Point<'a>>, Refusal> {
    input
        .deltas
        .iter()
        .filter_map(|Delta { collection, edit }| {
            let collection = match schema.bound(input.source, *collection) {
                Ok(collection) => collection,
                Err(_) => return Some(Err(Refusal::WrongCollection)),
            };
            if matches!(edit, DeltaEdit::Mark(_)) {
                return None;
            }
            Some(Point::new(collection, edit))
        })
        .collect()
}

pub(crate) fn packet_bytes(batch: &StoreBatch) -> usize {
    4 + batch
        .entries()
        .map(|(key, value)| 8 + key.len() + value.map_or(0, <[u8]>::len))
        .sum::<usize>()
}

pub(crate) fn fits_packet(
    schema: &Descriptor<'_>,
    store: &impl Store,
    jobs: &Jobs,
    input: &Batch,
    limit: usize,
    mut bytes: usize,
) -> Result<bool, Refusal> {
    if bytes > limit {
        return Ok(false);
    }
    let points = points(schema, input)?;
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for point in points {
        groups.entry(point.key.clone()).or_default().push(point);
    }
    for group in groups.values() {
        // The final put's text and byte fields survive whole in the primary record.
        if let Some((row, _)) = group.last().and_then(|point| point.put.as_ref()) {
            let room = row.fields.iter().try_fold(limit - bytes, |room, field| {
                let payload = match field {
                    exact_collection_api::Value::Text(value) => value.len(),
                    exact_collection_api::Value::Bytes(value) => value.len(),
                    _ => 0,
                };
                room.checked_sub(payload)
            });
            if room.is_none() {
                return Ok(false);
            }
        }
        let mut writes = Writes::default();
        stage_points(store, jobs, input.seq, group, &mut writes)?;
        bytes += packet_bytes(&writes.finish()?) - 4;
        if bytes > limit {
            return Ok(false);
        }
    }
    Ok(true)
}

fn stage_points(
    store: &impl Store,
    jobs: &Jobs,
    seq: u64,
    points: &[Point<'_>],
    writes: &mut Writes,
) -> Result<Counts, Refusal> {
    let mut rows = gather(store, points)?;
    let mut counts = Counts::default();

    for point in points {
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
        let old_generation = old
            .as_ref()
            .map(|record| coverage::at_row(store, jobs, point.collection, &record.position))
            .transpose()?;
        let visible = old
            .as_ref()
            .filter(|record| Some(record.generation) == old_generation);
        if let Some((body, position)) = &point.put {
            let generation = match &old {
                Some(record) if record.position == *position => {
                    old_generation.expect("queried previous position")
                }
                _ => coverage::at_row(store, jobs, point.collection, position)?,
            };
            let order = order_key(point.collection, position, generation)?;
            match visible {
                None => counts.inserted += 1,
                Some(record) if record.position != *position => counts.moved += 1,
                Some(record) if &record.body != *body => counts.edited += 1,
                Some(_) => counts.identical += 1,
            }
            if old_order.as_ref() != Some(&order) {
                if let Some(key) = old_order {
                    writes.delete(key);
                }
                writes.put(order, Vec::new());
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
                generation,
                stamp: seq,
            };
            let encoded = record.encode().map_err(|error| match error {
                Invalid::Number => Refusal::WrongNumber,
                _ => Refusal::WrongShape,
            })?;
            writes.put(point.key.clone(), encoded);
            *previous = Some(record);
        } else {
            counts.absent += u32::from(visible.is_none());
            counts.removed += u32::from(visible.is_some());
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
