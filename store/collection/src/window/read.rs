use super::{
    change::Body,
    run::{end, Held, Rows},
    Lease,
};
use crate::{
    coverage::{at_encoded, cut_prefix, split_version, SpanKeys},
    storage::{
        decode_cut, marker, order_prefix, primary_from_position, primary_key, read_row,
        visit_order, PrimaryRecord,
    },
    store_refusal, Engine,
};
use exact_collection_api::*;
use exact_store_api::{Bound, Range, Store};
use std::sync::Arc;

pub(super) struct Reader<'a, 'schema, S> {
    engine: &'a Engine<'schema, S>,
    pub collection: &'a Collection<'a>,
    pub prefix: &'a [Value],
    pub keys: SpanKeys,
    cut_family: Vec<u8>,
    pub source: SourceId,
}

pub(super) struct Side {
    pub positions: Vec<(Vec<u8>, u64)>,
    pub stop: Option<Edge>,
    pub target: Option<usize>,
}

type LocatedRow = (Vec<u8>, Arc<Held>);

impl<'a, 'schema, S: Store> Reader<'a, 'schema, S> {
    pub fn new(engine: &'a Engine<'schema, S>, demand: &'a Demand) -> Result<Self, Refusal> {
        if !demand.velocity_rows_per_second.is_finite() {
            return Err(Refusal::WrongNumber);
        }
        let (collection, source) = engine.collection_source(demand.collection)?;
        let keys = SpanKeys::from_cuts(collection, &demand.prefix, (&Cut::Low, &Cut::High))?;
        if let Anchor::At(at) = &demand.anchor {
            let matches =
                at.identity.collection == collection.id && at.identity.key == at.position.key;
            if !matches || !at.position.order.starts_with(&demand.prefix) {
                return Err(Refusal::WrongKey);
            }
            primary_key(collection, &at.identity.key)?;
            collection
                .position_key(&at.position)
                .map_err(|_| Refusal::WrongKey)?;
        }
        Ok(Self {
            engine,
            collection,
            prefix: &demand.prefix,
            cut_family: cut_prefix(collection.id, &keys.prefix),
            keys,
            source,
        })
    }

    pub fn locate(&self, at: &Located) -> Result<Option<LocatedRow>, Refusal> {
        let key = primary_key(self.collection, &at.identity.key)?;
        let Some(record) = self.engine.lookup_record(self.collection, &key)? else {
            return Ok(None);
        };
        if !record.position.order.starts_with(self.prefix) || record.identity != at.identity {
            return Ok(None);
        }
        let position = self.position(&record.position)?;
        Ok(Some((
            position,
            Arc::new(Held::new(key, record, &mut Vec::new())?),
        )))
    }

    pub fn position(&self, position: &Position) -> Result<Vec<u8>, Refusal> {
        self.collection
            .position_key(position)
            .map_err(|_| Refusal::WrongKey)
    }

    pub fn scan(&self, mut at: Vec<u8>, forward: bool, limit: usize) -> Result<Side, Refusal> {
        let mut positions = Vec::new();
        let boundary = if forward {
            &self.keys.hi
        } else {
            &self.keys.lo
        };
        let mut stop = Some(end(forward));
        while &at != boundary {
            let cover = at_encoded(
                &self.engine.store,
                &self.engine.jobs,
                self.collection.id,
                &self.keys.prefix,
                &at,
                !forward,
            )?;
            if cover.state() == Coverage::Hole {
                stop = Some(self.gap(&at, forward)?);
                break;
            }
            let next = self.next_cut(&at, boundary, forward)?;
            let (lo, hi) = if forward { (&at, &next) } else { (&next, &at) };
            let family = order_prefix(self.collection.id, &self.keys.prefix, cover.generation);
            let lo = [family.as_slice(), lo].concat();
            let hi = [family.as_slice(), hi].concat();
            visit_order(
                &self.engine.store,
                Range {
                    lo: Bound::Included(&lo),
                    hi: Bound::Excluded(&hi),
                    reverse: !forward,
                    limit: limit - positions.len(),
                },
                |key| {
                    positions.push((key[family.len()..].to_vec(), cover.generation));
                    Ok(())
                },
            )?;
            if positions.len() == limit {
                stop = None;
                break;
            }
            at = next;
        }
        Ok(Side {
            positions,
            stop,
            target: None,
        })
    }

    fn next_cut(&self, at: &[u8], boundary: &[u8], forward: bool) -> Result<Vec<u8>, Refusal> {
        let nearer = |cut: &[u8], other: &[u8]| {
            if forward {
                at < cut && cut < other
            } else {
                other < cut && cut < at
            }
        };
        let mut next = boundary.to_vec();
        if let Some(jobs) = self.engine.jobs.get(&self.collection.id) {
            for job in jobs
                .values()
                .filter(|job| job.span.prefix == self.keys.prefix)
            {
                for cut in [&job.span.lo, &job.span.hi] {
                    if nearer(cut, &next) {
                        next.clone_from(cut);
                    }
                }
            }
        }
        let (lo, hi) = if forward {
            (at, next.as_slice())
        } else {
            (next.as_slice(), at)
        };
        let mut lo = [self.cut_family.as_slice(), lo].concat();
        if forward {
            lo.extend(u64::MAX.to_be_bytes());
        }
        let hi = [self.cut_family.as_slice(), hi].concat();
        let mut point = Ok(None);
        self.engine
            .store
            .range(
                Range {
                    lo: Bound::Excluded(&lo),
                    hi: Bound::Excluded(&hi),
                    reverse: !forward,
                    limit: 1,
                },
                &mut |key, _| {
                    point = split_version(&key[self.cut_family.len()..])
                        .map(|(cut, _)| Some(cut.to_vec()));
                    false
                },
            )
            .map_err(store_refusal)?;
        Ok(point?.unwrap_or(next))
    }

    fn gap(&self, at: &[u8], forward: bool) -> Result<Edge, Refusal> {
        let tickets = self.engine.tickets.borrow();
        let loading = tickets.covers(self.collection.id, &self.keys.prefix, at, forward);
        Ok(Edge {
            state: if loading {
                EdgeState::Loading
            } else {
                EdgeState::Hole
            },
            cut: decode_cut(self.collection, self.prefix, at)?,
        })
    }

    pub fn patch(&self, lease: &Lease) -> Result<Rows, Refusal> {
        let mut held = lease.view.rows.as_ref().clone();
        if lease.points.is_empty() {
            return Ok(held);
        }
        for (key, _) in lease.points.iter() {
            if let Some(position) = lease.view.keys.get(key) {
                held.remove(position);
            }
        }
        // Each point's completion is computed once; a row that needs a field read is gathered.
        let mut missing = Vec::new();
        let mut ready = Vec::new();
        for (key, point) in lease.points.iter() {
            let record = match &point.body {
                Body::Ready(bytes, fields) => self.complete(lease, key, bytes, fields)?,
                Body::Deleted | Body::Gather => None,
            };
            if record.is_none() && !matches!(point.body, Body::Deleted) {
                missing.push(key.as_slice());
            }
            ready.push(record);
        }
        let mut fetched = self.read_rows(&missing)?.into_iter();
        let low = self.cut(&lease.view.low.cut)?;
        let high = self.cut(&lease.view.high.cut)?;
        let mut buffer = Vec::new();
        for ((key, point), ready) in lease.points.iter().zip(ready) {
            if matches!(point.body, Body::Deleted) {
                continue;
            }
            let record = match ready {
                Some(record) => record,
                None => {
                    read_row(self.collection, key, &mut fetched)?.ok_or(Refusal::DamagedStore)?
                }
            };
            if record.position.order.starts_with(self.prefix) {
                let position = self.position(&record.position)?;
                if low < position && position < high {
                    held.insert(
                        position,
                        Arc::new(Held::new(key.clone(), record, &mut buffer)?),
                    );
                }
            }
        }
        Ok(held)
    }

    /// A changed record with its fields apart from the commit, or from the held row whose
    /// summary is equal. None: a field must be read.
    fn complete(
        &self,
        lease: &Lease,
        key: &[u8],
        bytes: &[u8],
        fields: &[Option<Vec<u8>>],
    ) -> Result<Option<PrimaryRecord>, Refusal> {
        let mut record = PrimaryRecord::decode(bytes, marker(self.collection))
            .map_err(|_| Refusal::DamagedStore)?;
        let Some(mark) = marker(self.collection) else {
            return Ok(Some(record));
        };
        let held = lease
            .view
            .keys
            .get(key)
            .map(|position| &lease.view.rows[position]);
        let held = held.map(|held| (&held.value.row, &held.apart[..]));
        match (mark.complete)(
            self.collection,
            &mut record.body,
            &record.apart,
            fields,
            held,
        ) {
            None => return Err(Refusal::DamagedStore),
            Some(false) => return Ok(None),
            Some(true) => {}
        }
        Ok(Some(record))
    }

    /// Whole rows in one `get_many`, in `row_keys` order: today's key list with no field apart.
    fn read_rows(&self, records: &[&[u8]]) -> Result<Vec<Option<Vec<u8>>>, Refusal> {
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let store = &self.engine.store;
        if let Some(mark) = marker(self.collection) {
            return (mark.rows)(self.collection, records, store);
        }
        let values = store.get_many(records).map_err(store_refusal)?;
        if values.len() != records.len() {
            return Err(Refusal::DamagedStore);
        }
        Ok(values)
    }

    pub fn cut(&self, cut: &Cut) -> Result<Vec<u8>, Refusal> {
        self.collection
            .cut_key(self.prefix, cut)
            .map_err(|_| Refusal::WrongKey)
    }

    pub fn gather(
        &self,
        staged: impl Iterator<Item = (Vec<u8>, u64)>,
        mut rows: Rows,
    ) -> Result<Rows, Refusal> {
        let mut missing = Vec::new();
        for (position, generation) in staged {
            if rows
                .get(&position)
                .is_some_and(|row| row.generation == generation)
            {
                continue;
            }
            let key = primary_from_position(self.collection, &position)?;
            missing.push((position, generation, key));
        }
        if missing.is_empty() {
            return Ok(rows);
        }
        let keys: Vec<_> = missing.iter().map(|(_, _, key)| key.as_slice()).collect();
        let mut values = self.read_rows(&keys)?.into_iter();
        let mut buffer = Vec::new();
        for (position, generation, key) in missing {
            let record =
                read_row(self.collection, &key, &mut values)?.ok_or(Refusal::DamagedStore)?;
            if record.generation != generation || self.position(&record.position)? != position {
                return Err(Refusal::DamagedStore);
            }
            rows.insert(position, Arc::new(Held::new(key, record, &mut buffer)?));
        }
        Ok(rows)
    }
}
