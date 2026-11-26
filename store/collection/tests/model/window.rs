use crate::{consumer::Answer, order::*, reference::Reference};
use exact_collection_api::*;

const ROW_CAP: usize = 256;
const BYTE_CAP: usize = 4 * 1024 * 1024;
const LEAD: usize = 128;

impl Reference<'_> {
    pub fn window(&self, demand: &Demand, filling: [bool; 2]) -> Result<Answer, Refusal> {
        self.window_with_targets(demand, filling, [None; 2])
            .map(|(answer, _)| answer)
    }

    pub fn window_with_targets(
        &self,
        demand: &Demand,
        filling: [bool; 2],
        targets: [Option<usize>; 2],
    ) -> Result<(Answer, bool), Refusal> {
        let Demand {
            collection,
            prefix,
            anchor,
            before,
            after,
            velocity_rows_per_second,
        } = demand;
        let c = self.collection(*collection)?;
        let source = self.source(*collection)?;
        let whole = Span {
            prefix: prefix.clone(),
            lo: Cut::Low,
            hi: Cut::High,
        };
        if !valid_span(c, &whole) {
            return Err(Refusal::WrongSpan);
        }
        if !velocity_rows_per_second.is_finite() {
            return Err(Refusal::WrongNumber);
        }
        let head = self.resume(source)?.head;
        let rows = &self.state.collections[collection];
        let mut sorted: Vec<_> = rows
            .live
            .values()
            .map(|(row, _)| row)
            .filter(|row| row.at.position.order.starts_with(prefix))
            .collect();
        sorted.sort_by(|a, b| position_cmp(c, &a.at.position, &b.at.position));
        let mut loaded: Vec<_> = rows
            .intervals
            .iter()
            .filter(|span| span.prefix == *prefix)
            .collect();
        loaded.sort_by(|a, b| cut_cmp(c, &a.lo, &b.lo));
        let view = View { c, sorted, loaded };
        let edge_at_gap = |cut: Cut, forward| {
            let covered = self.state.tickets.values().any(|t| {
                t.collection == *collection
                    && t.span.prefix == *prefix
                    && if forward {
                        cut_cmp(c, &t.span.lo, &cut).is_le() && cut_cmp(c, &cut, &t.span.hi).is_lt()
                    } else {
                        cut_cmp(c, &t.span.lo, &cut).is_lt() && cut_cmp(c, &cut, &t.span.hi).is_le()
                    }
            });
            Edge {
                state: if covered {
                    EdgeState::Loading
                } else if self.seed_no_hole {
                    EdgeState::Loaded
                } else {
                    EdgeState::Hole
                },
                cut,
            }
        };

        let center = match view.anchor(anchor)? {
            Ok(center) => center,
            Err(Some((cut, forward))) => {
                let edge = edge_at_gap(cut, forward);
                return Ok((
                    Answer {
                        head,
                        anchor: None,
                        low: edge.clone(),
                        high: edge,
                        rows: vec![],
                    },
                    false,
                ));
            }
            Err(None) => {
                return Ok((
                    Answer {
                        head,
                        anchor: None,
                        low: end(false),
                        high: end(true),
                        rows: vec![],
                    },
                    false,
                ))
            }
        };
        let mut first = center;
        let mut last = center;
        for _ in 0..*before {
            if !view.continues(first, false) {
                break;
            }
            first -= 1;
        }
        for _ in 0..*after {
            if !view.continues(last, true) {
                break;
            }
            last += 1;
        }
        let visible = last - first + 1;
        let mut bytes = 4 + view.sorted[first..=last]
            .iter()
            .map(|p| presented_bytes(p))
            .sum::<usize>();
        for (used, limit) in [(visible, ROW_CAP), (bytes, BYTE_CAP)] {
            if used > limit {
                let (before, after) =
                    view.largest_visible(first, center, last, *velocity_rows_per_second >= 0.0);
                return Err(Refusal::OversizeDemand(DemandSize {
                    size: Size {
                        actual: used as u64,
                        limit: limit as u64,
                    },
                    before,
                    after,
                }));
            }
        }
        let forward = *velocity_rows_per_second >= 0.0;
        let mut clipped = false;
        for (forward, extra) in [(forward, LEAD), (!forward, visible)] {
            let visible_side = if forward {
                last - center
            } else {
                center - first
            };
            let count = targets[usize::from(forward)]
                .map_or(extra, |total| total.saturating_sub(visible_side));
            for _ in 0..count {
                let edge = if forward { last } else { first };
                if !view.continues(edge, forward) {
                    break;
                }
                let next = if forward { edge + 1 } else { edge - 1 };
                let charge = presented_bytes(view.sorted[next]);
                if last - first + 1 == ROW_CAP || bytes + charge > BYTE_CAP {
                    clipped = true;
                    break;
                }
                bytes += charge;
                if forward {
                    last = next;
                } else {
                    first = next;
                }
            }
        }

        let edge = |index, forward, is_filling| {
            let (near, far, next) = view.beyond(index, forward);
            if let Some(cut) = view.gap(&near, &far, forward) {
                return edge_at_gap(cut, forward);
            }
            if next.is_some() {
                Edge {
                    state: if is_filling {
                        EdgeState::Filling
                    } else {
                        EdgeState::Loaded
                    },
                    cut: near,
                }
            } else {
                end(forward)
            }
        };
        Ok((
            Answer {
                head,
                anchor: Some(view.sorted[center].at.clone()),
                low: edge(first, false, filling[0]),
                high: edge(last, true, filling[1]),
                rows: view.sorted[first..=last]
                    .iter()
                    .map(|&row| row.clone())
                    .collect(),
            },
            clipped,
        ))
    }

    pub fn receipt(
        &self,
        demand: &Demand,
        answer: &Answer,
        old: Option<&Answer>,
        base: u64,
    ) -> Receipt {
        self.delivery(demand, answer, old, (1, 1, base))
    }

    pub fn delivery(
        &self,
        demand: &Demand,
        answer: &Answer,
        old: Option<&Answer>,
        view: (u64, u64, u64),
    ) -> Receipt {
        let (lease, generation, base) = view;
        let changes = match old {
            None => Changes::Reset(answer.rows.clone()),
            Some(old) => Changes::Edit(diff(
                self.collection(demand.collection).unwrap(),
                &old.rows,
                &answer.rows,
            )),
        };
        Receipt {
            grant: self.grant,
            lease,
            generation,
            base,
            next: base + 1,
            head: answer.head,
            collection: demand.collection,
            prefix: demand.prefix.clone(),
            anchor: answer.anchor.clone(),
            low: answer.low.clone(),
            high: answer.high.clone(),
            changes,
        }
    }
}

struct View<'a> {
    c: &'a Collection<'a>,
    sorted: Vec<&'a Presented>,
    loaded: Vec<&'a Span>,
}

type AnchorResult = Result<usize, Option<(Cut, bool)>>;

impl View<'_> {
    fn anchor(&self, anchor: &Anchor) -> Result<AnchorResult, Refusal> {
        let (index, from, forward) = match anchor {
            Anchor::Start => (0, Cut::Low, true),
            Anchor::End => (self.sorted.len().saturating_sub(1), Cut::High, false),
            Anchor::At(Located { identity, position }) => {
                let prefix = &position.order[..position.order.len().min(self.c.prefix_len)];
                let bound = Span {
                    prefix: prefix.to_vec(),
                    lo: Cut::Before(position.clone()),
                    hi: Cut::After(position.clone()),
                };
                if identity.collection != self.c.id
                    || identity.key != position.key
                    || !valid_span(self.c, &bound)
                {
                    return Err(Refusal::WrongKey);
                }
                if let Some(index) = self
                    .sorted
                    .iter()
                    .position(|row| &row.at.identity == identity)
                {
                    return Ok(Ok(index));
                }
                // A deleted anchor seeks from before its old position through a loaded successor path.
                let index = self.sorted.partition_point(|row| {
                    position_cmp(self.c, &row.at.position, position).is_lt()
                });
                (index, bound.lo, true)
            }
        };
        let row = self.sorted.get(index);
        let to = through(row.copied(), forward);
        if let Some(gap) = self.gap(&from, &to, forward) {
            return Ok(Err(Some((gap, forward))));
        }
        if row.is_some() {
            return Ok(Ok(index));
        }
        if matches!(anchor, Anchor::At(_)) && index > 0 {
            let preceding = through(Some(self.sorted[index - 1]), false);
            if let Some(gap) = self.gap(&from, &preceding, false) {
                return Ok(Err(Some((gap, false))));
            }
            return Ok(Ok(index - 1));
        }
        Ok(Err(None))
    }

    fn largest_visible(
        &self,
        first: usize,
        center: usize,
        last: usize,
        forward: bool,
    ) -> (u32, u32) {
        let mut right = last;
        let mut bytes = 4 + self.sorted[center..=right]
            .iter()
            .map(|row| presented_bytes(row))
            .sum::<usize>();
        let mut best = (0, 0);
        let score = |(before, after)| (before + after, if forward { after } else { before });
        for left in (first..=center).rev() {
            if left != center {
                bytes += presented_bytes(self.sorted[left]);
            }
            while right > center && (right - left + 1 > ROW_CAP || bytes > BYTE_CAP) {
                bytes -= presented_bytes(self.sorted[right]);
                right -= 1;
            }
            if right - left + 1 > ROW_CAP || bytes > BYTE_CAP {
                break;
            }
            let pair = ((center - left) as u32, (right - center) as u32);
            if score(pair) > score(best) {
                best = pair;
            }
        }
        best
    }

    fn continues(&self, index: usize, forward: bool) -> bool {
        let (near, far, next) = self.beyond(index, forward);
        next.is_some() && self.gap(&near, &far, forward).is_none()
    }

    fn beyond(&self, index: usize, forward: bool) -> (Cut, Cut, Option<&Presented>) {
        let next = if forward {
            Some(index + 1)
        } else {
            index.checked_sub(1)
        };
        let row = next.and_then(|i| self.sorted.get(i)).copied();
        let near = approach(Some(self.sorted[index]), !forward);
        (near, through(row, forward), row)
    }

    fn gap<'a>(&'a self, from: &'a Cut, to: &Cut, forward: bool) -> Option<Cut> {
        let compare = |a: &Cut, b: &Cut| {
            let order = cut_cmp(self.c, a, b);
            if forward {
                order
            } else {
                order.reverse()
            }
        };
        let mut cursor = from;
        let mut extend = |span: &'a Span| {
            let (start, end) = if forward {
                (&span.lo, &span.hi)
            } else {
                (&span.hi, &span.lo)
            };
            if compare(start, cursor).is_le() && compare(cursor, end).is_lt() {
                cursor = end;
            }
        };
        if forward {
            self.loaded.iter().copied().for_each(&mut extend);
        } else {
            self.loaded.iter().rev().copied().for_each(&mut extend);
        }
        compare(cursor, to).is_lt().then(|| cursor.clone())
    }
}

fn through(row: Option<&Presented>, forward: bool) -> Cut {
    approach(row, if row.is_some() { !forward } else { forward })
}

fn approach(row: Option<&Presented>, forward: bool) -> Cut {
    match (row, forward) {
        (Some(row), true) => Cut::Before(row.at.position.clone()),
        (Some(row), false) => Cut::After(row.at.position.clone()),
        (None, true) => Cut::High,
        (None, false) => Cut::Low,
    }
}

fn end(forward: bool) -> Edge {
    Edge {
        state: EdgeState::End,
        cut: approach(None, forward),
    }
}

fn diff(c: &Collection<'_>, old: &Run, next: &Run) -> Edits {
    let mut working = old.clone();
    let mut edits = Vec::new();
    for index in (0..working.len()).rev() {
        if !next
            .iter()
            .any(|row| row.at.identity == working[index].at.identity)
        {
            let identity = working.remove(index).at.identity;
            edits.push(Edit::Delete(Delete {
                index: index as u32,
                identity,
            }));
        }
    }
    for row in next {
        if let Some(from) = working
            .iter()
            .position(|old| old.at.identity == row.at.identity)
        {
            if working[from].at.position != row.at.position {
                let mut moved = working.remove(from);
                moved.at = row.at.clone();
                let to = working.partition_point(|old| {
                    position_cmp(c, &old.at.position, &row.at.position).is_lt()
                });
                working.insert(to, moved);
                edits.push(Edit::Move(Move {
                    from: from as u32,
                    to: to as u32,
                    at: row.at.clone(),
                }));
            }
        } else {
            let index = working
                .partition_point(|old| position_cmp(c, &old.at.position, &row.at.position).is_lt());
            working.insert(index, row.clone());
            edits.push(Edit::Insert(Insert {
                index: index as u32,
                row: row.clone(),
            }));
        }
    }
    for (index, (old, row)) in working.iter().zip(next).enumerate() {
        assert_eq!(old.at, row.at);
        if old.row != row.row {
            edits.push(Edit::Update(Update {
                index: index as u32,
                row: row.clone(),
            }));
        }
    }
    edits
}

fn presented_bytes(p: &Presented) -> usize {
    fn value(v: &Value) -> usize {
        1 + match v {
            Value::Null => 0,
            Value::Unsigned(_) | Value::Signed(_) | Value::Number(_) => 8,
            Value::Boolean(_) => 1,
            Value::Text(s) => 4 + s.len(),
            Value::Bytes(b) => 4 + b.len(),
        }
    }
    32 + p
        .at
        .identity
        .key
        .iter()
        .chain(&p.at.position.order)
        .chain(&p.at.position.key)
        .chain(&p.row.fields)
        .map(value)
        .sum::<usize>()
}
