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
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Writes {
    operations: Vec<Operation>,
    bytes: u64,
    pub(crate) orders: Option<BTreeSet<Vec<u8>>>,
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

    fn order(&mut self, old: Option<Vec<u8>>, next: Option<Vec<u8>>) {
        if old == next {
            return;
        }
        if let Some(key) = old {
            if let Some(orders) = &mut self.orders {
                orders.remove(&key);
            }
            self.delete(key);
        }
        if let Some(key) = next {
            if let Some(orders) = &mut self.orders {
                orders.insert(key.clone());
            }
            self.put(key, Vec::new());
        }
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

pub(crate) struct Point<'a> {
    pub(crate) collection: &'a Collection<'a>,
    pub(crate) key: Vec<u8>,
    pub(crate) put: Option<(&'a Row, Position)>,
}

impl<'a> Point<'a> {
    fn new(collection: &'a Collection<'a>, edit: &'a DeltaEdit) -> Result<Self, Refusal> {
        match edit {
            DeltaEdit::Put(row) => Self::put(collection, row),
            DeltaEdit::Remove(key) => Ok(Self {
                collection,
                key: primary_key(collection, key)?,
                put: None,
            }),
            _ => unreachable!("point edit"),
        }
    }

    pub(crate) fn put(collection: &'a Collection<'a>, row: &'a Row) -> Result<Self, Refusal> {
        let position = collection.position(row).map_err(|error| match error {
            Invalid::Number => Refusal::WrongNumber,
            _ => Refusal::WrongShape,
        })?;
        Ok(Self {
            collection,
            key: primary_key(collection, &position.key)?,
            put: Some((row, position)),
        })
    }

    pub(crate) fn apply(
        self,
        store: &impl Store,
        jobs: &Jobs,
        seq: u64,
        rows: &mut Rows,
        writes: &mut Writes,
        counts: &mut Counts,
    ) -> Result<(), Refusal> {
        let point = self;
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
            writes.order(old_order, Some(order));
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
            if old_order.is_some() {
                writes.order(old_order, None);
                writes.delete(point.key);
            }
        }
        Ok(())
    }
}

pub(crate) fn points<'a>(
    schema: &'a Descriptor<'_>,
    input: &'a Batch,
) -> Result<Vec<Point<'a>>, Refusal> {
    input
        .deltas
        .iter()
        .filter_map(|Delta { collection, edit }| {
            let collection = match schema.bound(input.source, *collection) {
                Ok(collection) => collection,
                Err(_) => return Some(Err(Refusal::WrongCollection)),
            };
            if matches!(edit, DeltaEdit::Mark(_) | DeltaEdit::Replace(_)) {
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
    for group in groups.into_values() {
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
        let mut rows = Rows::new();
        gather(
            store,
            &mut rows,
            group
                .iter()
                .map(|point| (point.key.as_slice(), point.collection)),
        )?;
        let mut counts = Counts::default();
        for point in group {
            point.apply(store, jobs, input.seq, &mut rows, &mut writes, &mut counts)?;
        }
        bytes += packet_bytes(&writes.finish()?) - 4;
        if bytes > limit {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) type Rows = BTreeMap<Vec<u8>, Option<PrimaryRecord>>;

pub(crate) fn gather<'a>(
    store: &impl Store,
    rows: &mut Rows,
    keys: impl Iterator<Item = (&'a [u8], &'a Collection<'a>)>,
) -> Result<(), Refusal> {
    let keys: BTreeMap<_, _> = keys.filter(|(key, _)| !rows.contains_key(*key)).collect();
    if keys.is_empty() {
        return Ok(());
    }
    let key_refs: Vec<_> = keys.keys().copied().collect();
    let values = store.get_many(&key_refs).map_err(definite_refusal)?;
    if values.len() != keys.len() {
        return Err(Refusal::DamagedStore);
    }
    for ((key, collection), value) in keys.into_iter().zip(values) {
        rows.insert(key.to_vec(), read_primary(collection, key, value)?);
    }
    Ok(())
}
