//! Place a repeated child interval in a validated, acyclic declaration tree.
use alloc::{collections::BTreeMap, vec::Vec};
#[derive(Clone, Copy)]
pub struct Interval<I> {
    pub parent: I,
    pub first: u32,
    last: u32,
}
impl<I: Copy + Eq> Interval<I> {
    pub fn new(mut sites: impl Iterator<Item = (Option<I>, u32)>) -> Option<Self> {
        let (parent, first) = sites.next()?;
        let mut span = Self {
            parent: parent?,
            first,
            last: first,
        };
        for (_, order) in sites {
            span.first = span.first.min(order);
            span.last = span.last.max(order);
        }
        Some(span)
    }
    pub fn contains(&self, parent: Option<I>, order: u32) -> bool {
        parent == Some(self.parent) && (self.first..=self.last).contains(&order)
    }
}
pub fn schedule<I: Copy + Ord>(
    nodes: impl Iterator<Item = (I, Option<I>, u32)>,
    span: Option<Interval<I>>,
) -> (Vec<I>, Option<(I, usize)>) {
    let mut children = BTreeMap::<Option<I>, Vec<(u32, Option<I>)>>::new();
    for (id, parent, order) in nodes {
        if !span.is_some_and(|s| s.contains(parent, order)) {
            children.entry(parent).or_default().push((order, Some(id)));
        }
    }
    if let Some(s) = span {
        children
            .entry(Some(s.parent))
            .or_default()
            .push((s.first, None));
    }
    for siblings in children.values_mut() {
        siblings.sort_by(|a, b| b.cmp(a));
    }
    let mut pending = children.remove(&None).unwrap_or_default();
    let mut order = Vec::new();
    let mut marker = None;
    while let Some((_, site)) = pending.pop() {
        if let Some(id) = site {
            order.push(id);
            pending.extend(children.remove(&Some(id)).into_iter().flatten());
        } else {
            marker = span.map(|s| (s.parent, order.len()));
        }
    }
    (order, marker)
}
