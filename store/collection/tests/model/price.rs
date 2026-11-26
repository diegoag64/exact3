//! Sizes of submitted entries under LLP 1172.026.005 §4.

use crate::order::cut_cmp;
use exact_collection_api::*;
use std::collections::BTreeSet;

pub const BATCH_LIMIT: usize = 4 * 1024 * 1024;
const KEY_LIMIT: usize = 1_024;
const NAMESPACE: usize = 6;
const FAMILY: usize = NAMESPACE + 1;
const ORDER: usize = FAMILY + 4;
const GENERATION: usize = 8;
const HEADER: usize = 6;

pub struct Charge {
    bytes: usize,
    counters: BTreeSet<CollectionId>,
}

impl Charge {
    pub fn new(state: &SourceState) -> Self {
        let mut bytes = HEADER + NAMESPACE + "head".len() + 8;
        if let SourceState::Advance(advance) = state {
            bytes += HEADER + NAMESPACE + "state".len() + advance.next.len();
        }
        Self {
            bytes,
            counters: BTreeSet::new(),
        }
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn finish(self) -> Result<(), Refusal> {
        if self.bytes > BATCH_LIMIT {
            return Err(Refusal::OversizeBatch(Size {
                actual: self.bytes as u64,
                limit: BATCH_LIMIT as u64,
            }));
        }
        Ok(())
    }

    fn entry(&mut self, key: usize, value: usize) -> Result<(), Refusal> {
        check_key(key)?;
        self.bytes += HEADER + key + value;
        Ok(())
    }

    pub fn put(
        &mut self,
        row: &Presented,
        previous: Option<(&Position, bool)>,
    ) -> Result<(), Refusal> {
        let position = &row.at.position;
        let order = order_bytes(position);
        check_key(order)?;
        if previous.is_none_or(|(old, detached)| old != position || detached) {
            if let Some((old, _)) = previous {
                self.entry(order_bytes(old), 0)?;
            }
            self.entry(order, 0)?;
        }

        // Version, framed row, identity, order/key projections, generation and source stamp.
        let body = 1
            + 12
            + vector_bytes(&row.row.fields)
            + 4
            + vector_bytes(&row.at.identity.key)
            + vector_bytes(&position.order)
            + vector_bytes(&position.key)
            + 8
            + 8;
        self.entry(primary_bytes(&position.key)?, body)
    }

    pub fn remove(&mut self, key: &[Value], previous: Option<&Position>) -> Result<(), Refusal> {
        let primary = primary_bytes(key)?;
        if let Some(old) = previous {
            self.entry(order_bytes(old), 0)?;
            self.entry(primary, 0)?;
        }
        Ok(())
    }

    pub fn coverage(
        &mut self,
        collection: &Collection<'_>,
        old: &[Span],
        span: &Span,
        cover: Coverage,
    ) -> Result<(), Refusal> {
        let prefix = span.prefix.iter().map(component_bytes).sum::<usize>();
        let suffix = |cut| cut_bytes(collection, cut);
        // A change point carries the state and active generation.
        let mut cuts = vec![&span.lo, &span.hi];
        if cover == Coverage::Loaded {
            cuts.extend(
                old.iter()
                    .filter(|prior| prior.prefix == span.prefix)
                    .flat_map(|prior| [&prior.lo, &prior.hi])
                    .filter(|cut| {
                        cut_cmp(collection, &span.lo, cut).is_lt()
                            && cut_cmp(collection, cut, &span.hi).is_lt()
                    }),
            );
            cuts.sort_by(|a, b| cut_cmp(collection, a, b));
            cuts.dedup();
        }
        for cut in cuts {
            self.entry(ORDER + prefix + suffix(cut) + GENERATION, 1 + GENERATION)?;
        }
        if cover == Coverage::Hole {
            // The initial job has a shared prefix, two cuts, a displaced generation and no cursor.
            let job = 3 * 4 + prefix + suffix(&span.lo) + suffix(&span.hi) + GENERATION + 1;
            self.entry(FAMILY + GENERATION, job)?;
            if self.counters.insert(collection.id) {
                self.entry(FAMILY, GENERATION)?;
            }
        }
        Ok(())
    }
}

pub fn order_bytes(position: &Position) -> usize {
    ORDER
        + GENERATION
        + 2
        + position
            .order
            .iter()
            .chain(&position.key)
            .map(component_bytes)
            .sum::<usize>()
}

fn cut_bytes(collection: &Collection<'_>, cut: &Cut) -> usize {
    match cut {
        Cut::Low | Cut::High => 1,
        Cut::Before(position) | Cut::After(position) => {
            2 + position.order[collection.prefix_len..]
                .iter()
                .chain(&position.key)
                .map(component_bytes)
                .sum::<usize>()
        }
    }
}

pub fn primary_bytes(key: &[Value]) -> Result<usize, Refusal> {
    let len = FAMILY + key.iter().map(component_bytes).sum::<usize>();
    check_key(len)?;
    Ok(len)
}

fn check_key(len: usize) -> Result<(), Refusal> {
    if (1..=KEY_LIMIT).contains(&len) {
        Ok(())
    } else {
        Err(Refusal::WrongKey)
    }
}

fn component_bytes(value: &Value) -> usize {
    match value {
        Value::Null => unreachable!("validated key projection"),
        Value::Unsigned(_) | Value::Signed(_) | Value::Number(_) => 8,
        Value::Boolean(_) => 1,
        Value::Text(text) => escaped_bytes(text.as_bytes()),
        Value::Bytes(bytes) => escaped_bytes(bytes),
    }
}

fn escaped_bytes(bytes: &[u8]) -> usize {
    2 + bytes.len() + bytes.iter().filter(|&&byte| byte == 0).count()
}

fn vector_bytes(values: &[Value]) -> usize {
    4 + values
        .iter()
        .map(|value| {
            1 + match value {
                Value::Null => 0,
                Value::Unsigned(_) | Value::Signed(_) | Value::Number(_) => 8,
                Value::Boolean(_) => 1,
                Value::Text(text) => 4 + text.len(),
                Value::Bytes(bytes) => 4 + bytes.len(),
            }
        })
        .sum::<usize>()
}
