use super::read::{Reader, Side};
use crate::storage::PrimaryRecord;
use exact_collection_api::ordered::{Map, Set};
use exact_collection_api::*;
use exact_store_api::Store;
use std::sync::Arc;

const ROW_CAP: usize = 256;
const BYTE_CAP: usize = 4 * 1024 * 1024;
const LEAD: usize = 128;
const REFILL_AT: usize = 64;

pub(super) type Rows = Map<Vec<u8>, Arc<Held>>;

pub(super) struct Held {
    pub key: Vec<u8>,
    pub generation: u64,
    pub value: Presented,
    bytes: usize,
}

impl Held {
    pub fn new(key: Vec<u8>, record: PrimaryRecord) -> Result<Self, Refusal> {
        let value = Presented {
            at: Located {
                identity: record.identity,
                position: record.position,
            },
            row: record.body,
        };
        let mut bytes = Vec::new();
        value.write(&mut bytes).map_err(|_| Refusal::DamagedStore)?;
        Ok(Self {
            key,
            generation: record.generation,
            value,
            bytes: bytes.len(),
        })
    }
}

/// A settled answer to the last accepted demand.
#[derive(Clone)]
pub struct View {
    pub head: u64,
    pub anchor: Option<Located>,
    pub low: Edge,
    pub high: Edge,
    forward: bool,
    pub(super) rows: Arc<Rows>,
    pub(super) keys: Arc<Set<Vec<u8>>>,
}

impl View {
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &Presented> {
        self.rows.values().map(|row| &row.value)
    }

    pub(super) fn same(&self, other: &Self) -> bool {
        self.anchor == other.anchor
            && self.low == other.low
            && self.high == other.high
            && self.rows.len() == other.rows.len()
            && self
                .rows
                .values()
                .zip(other.rows.values())
                .all(|(a, b)| Arc::ptr_eq(a, b) || a.value == b.value)
    }

    pub(super) fn reuse(&self, demand: &Demand) -> Option<Self> {
        let Anchor::At(at) = &demand.anchor else {
            return None;
        };
        let (index, held) = self
            .rows
            .values()
            .enumerate()
            .find(|(_, row)| row.value.at.identity == at.identity)?;
        let forward = demand.velocity_rows_per_second >= 0.0;
        if forward != self.forward {
            return None;
        }
        let remaining = [
            index.checked_sub(demand.before as usize)?,
            (self.rows.len() - index - 1).checked_sub(demand.after as usize)?,
        ];
        let lead = if forward { &self.high } else { &self.low };
        if remaining[usize::from(forward)] <= REFILL_AT
            && matches!(lead.state, EdgeState::Filling | EdgeState::Loaded)
        {
            return None;
        }
        Some(Self {
            anchor: Some(held.value.at.clone()),
            ..self.clone()
        })
    }
}

type Slot = (Vec<u8>, u64);

pub(super) fn read(
    reader: &Reader<'_, '_, impl Store>,
    demand: &Demand,
    prior: Option<&View>,
    dirty: Option<&Set<Vec<u8>>>,
    coverage_changed: bool,
    head: u64,
) -> Result<View, Refusal> {
    let forward = demand.velocity_rows_per_second >= 0.0;
    let mut held = prior.map_or_else(Rows::new, |run| run.rows.as_ref().clone());
    held.retain(|_, row| dirty.is_none_or(|dirty| !dirty.contains(&row.key)));
    let center = match &demand.anchor {
        Anchor::Start => seek(reader, reader.keys.lo.clone(), true, false)?,
        Anchor::End => seek(reader, reader.keys.hi.clone(), false, false)?,
        Anchor::At(at) => {
            let local = (!coverage_changed)
                .then(|| {
                    held.iter()
                        .find(|(_, row)| row.value.at.identity == at.identity)
                })
                .flatten();
            if let Some((pos, row)) = local {
                Ok((pos.clone(), row.generation))
            } else if let Some((pos, row)) = reader.locate(at)? {
                let generation = row.generation;
                held.insert(pos.clone(), row);
                Ok((pos, generation))
            } else {
                let cut = near(&reader.position(&at.position)?, false);
                seek(reader, cut, true, true)?
            }
        }
    };
    let center = match center {
        Ok(center) => center,
        Err(gap) => {
            return Ok(View {
                head,
                anchor: None,
                low: gap.clone().unwrap_or_else(|| end(false)),
                high: gap.unwrap_or_else(|| end(true)),
                forward,
                rows: Arc::default(),
                keys: Arc::default(),
            })
        }
    };
    let amounts = [demand.before as usize, demand.after as usize];
    let visible_cap = amounts[0]
        .saturating_add(amounts[1])
        .saturating_add(1)
        .min(ROW_CAP);
    let side = |forward_side, amount: usize| {
        let extra = if forward_side == forward {
            LEAD
        } else {
            visible_cap
        };
        reader.scan(
            near(&center.0, forward_side),
            forward_side,
            amount.saturating_add(extra).min(ROW_CAP) + 1,
        )
    };
    let sides = [side(false, amounts[0])?, side(true, amounts[1])?];
    let visible = [0, 1].map(|i| amounts[i].min(sides[i].positions.len()));
    let lengths = [0, 1].map(|side| {
        let extra = if side == usize::from(forward) {
            LEAD
        } else {
            visible.iter().sum::<usize>() + 1
        };
        visible[side]
            .saturating_add(extra)
            .min(sides[side].positions.len())
            .min(ROW_CAP.max(visible[side]))
    });
    let slots = |counts: [usize; 2]| {
        std::iter::once(&center).chain(
            sides
                .iter()
                .zip(counts)
                .flat_map(|(side, count)| side.positions.iter().take(count)),
        )
    };
    let mut bodies = reader.gather(slots(lengths).cloned(), held)?;
    let anchor = bodies.get(&center.0).ok_or(Refusal::DamagedStore)?;
    let origin = (anchor.value.at.clone(), anchor.bytes);
    let sizes = [0, 1].map(|i| {
        sides[i]
            .positions
            .iter()
            .take(lengths[i])
            .map(|(pos, _)| bodies[pos].bytes)
            .collect::<Vec<_>>()
    });
    let count = trim(visible, &sizes, origin.1, forward)?;
    let low = edge(&bodies, &sides[0], &center, count[0], false);
    let high = edge(&bodies, &sides[1], &center, count[1], true);
    let mut rows = Rows::new();
    for pos in slots(count) {
        rows.insert(
            pos.0.clone(),
            bodies.remove(&pos.0).ok_or(Refusal::DamagedStore)?,
        );
    }
    let keys = rows.values().map(|held| held.key.clone()).collect();
    Ok(View {
        head,
        anchor: Some(origin.0),
        low,
        high,
        forward,
        rows: Arc::new(rows),
        keys: Arc::new(keys),
    })
}

fn near(position: &[u8], forward: bool) -> Vec<u8> {
    let mut cut = position.to_vec();
    *cut.last_mut()
        .unwrap_or_else(|| crate::invariant("position discriminator")) =
        if forward { 2 } else { 0 };
    cut
}

fn seek(
    reader: &Reader<'_, '_, impl Store>,
    at: Vec<u8>,
    forward: bool,
    fallback: bool,
) -> Result<Result<Slot, Option<Edge>>, Refusal> {
    let side = reader.scan(at.clone(), forward, 1)?;
    if let Some(row) = side.positions.into_iter().next() {
        return Ok(Ok(row));
    }
    let gap = side.stop.filter(|edge| edge.state != EdgeState::End);
    if gap.is_none() && fallback {
        return seek(reader, at, false, false);
    }
    Ok(Err(gap))
}

pub(super) fn end(forward: bool) -> Edge {
    Edge {
        state: EdgeState::End,
        cut: if forward { Cut::High } else { Cut::Low },
    }
}

fn edge(rows: &Rows, side: &Side, center: &Slot, count: usize, forward: bool) -> Edge {
    if count == side.positions.len() {
        if let Some(edge) = &side.stop {
            return edge.clone();
        }
    }
    let outer = if count == 0 {
        center
    } else {
        &side.positions[count - 1]
    };
    let position = rows[&outer.0].value.at.position.clone();
    Edge {
        state: EdgeState::Loaded,
        cut: if forward {
            Cut::After(position)
        } else {
            Cut::Before(position)
        },
    }
}

fn trim(
    visible: [usize; 2],
    sizes: &[Vec<usize>; 2],
    center: usize,
    forward: bool,
) -> Result<[usize; 2], Refusal> {
    let rows = visible.iter().sum::<usize>() + 1;
    let mut bytes = 4
        + center
        + sizes
            .iter()
            .zip(visible)
            .map(|(sizes, n)| sizes[..n].iter().sum::<usize>())
            .sum::<usize>();
    if rows > ROW_CAP || bytes > BYTE_CAP {
        let (actual, limit) = if rows > ROW_CAP {
            (rows, ROW_CAP)
        } else {
            (bytes, BYTE_CAP)
        };
        let [before, after] = largest(visible, sizes, center, forward);
        return Err(Refusal::OversizeDemand(DemandSize {
            size: Size {
                actual: actual as u64,
                limit: limit as u64,
            },
            before: before as u32,
            after: after as u32,
        }));
    }
    let mut kept = visible;
    for side in [usize::from(forward), usize::from(!forward)] {
        for charge in &sizes[side][visible[side]..] {
            if bytes + charge > BYTE_CAP || kept.iter().sum::<usize>() + 1 == ROW_CAP {
                break;
            }
            bytes += charge;
            kept[side] += 1;
        }
    }
    Ok(kept)
}

fn largest(
    visible: [usize; 2],
    sizes: &[Vec<usize>; 2],
    center: usize,
    forward: bool,
) -> [usize; 2] {
    let mut best = [0, 0];
    let mut right = visible[1];
    let mut bytes = 4 + center + sizes[1][..right].iter().sum::<usize>();
    let score =
        |[before, after]: [usize; 2]| (before + after, if forward { after } else { before });
    for left in 0..=visible[0] {
        if left != 0 {
            bytes += sizes[0][left - 1];
        }
        while right > 0 && (left + right >= ROW_CAP || bytes > BYTE_CAP) {
            right -= 1;
            bytes -= sizes[1][right];
        }
        if left >= ROW_CAP || bytes > BYTE_CAP {
            break;
        }
        if score([left, right]) > score(best) {
            best = [left, right];
        }
    }
    best
}
