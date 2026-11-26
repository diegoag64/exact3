use super::run::{end, Held, Rows};
use crate::{
    coverage::{at_encoded, cut_prefix, split_version, SpanKeys},
    definite_refusal, point,
    storage::{decode_cut, order_prefix, primary_from_position, primary_key, visit_order},
    Engine,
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
}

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

    pub fn locate(&self, at: &Located) -> Result<Option<(Vec<u8>, Arc<Held>)>, Refusal> {
        let key = primary_key(self.collection, &at.identity.key)?;
        let Some(record) = self.engine.lookup_record(self.collection, &key)? else {
            return Ok(None);
        };
        if !record.position.order.starts_with(self.prefix) || record.identity != at.identity {
            return Ok(None);
        }
        let position = self.position(&record.position)?;
        Ok(Some((position, Arc::new(Held::new(key, record)?))))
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
        Ok(Side { positions, stop })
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
            .map_err(definite_refusal)?;
        Ok(point?.unwrap_or(next))
    }

    fn gap(&self, at: &[u8], forward: bool) -> Result<Edge, Refusal> {
        let loading =
            self.engine
                .tickets
                .covers(self.collection.id, &self.keys.prefix, at, forward);
        Ok(Edge {
            state: if loading {
                EdgeState::Loading
            } else {
                EdgeState::Hole
            },
            cut: decode_cut(self.collection, self.prefix, at)?,
        })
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
        let mut records = point::Rows::new();
        point::gather(
            &self.engine.store,
            &mut records,
            missing
                .iter()
                .map(|(_, _, key)| (key.as_slice(), self.collection)),
        )?;
        for (position, generation, key) in missing {
            let record = records
                .remove(&key)
                .flatten()
                .ok_or(Refusal::DamagedStore)?;
            if record.generation != generation || self.position(&record.position)? != position {
                return Err(Refusal::DamagedStore);
            }
            rows.insert(position, Arc::new(Held::new(key, record)?));
        }
        Ok(rows)
    }
}
