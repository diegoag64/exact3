use super::SpanKeys;
use exact_store_api::Bound;
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Spans(BTreeMap<Vec<u8>, Intervals>);
type Intervals = BTreeMap<Vec<u8>, Vec<u8>>;

impl Spans {
    pub(crate) fn add(&mut self, span: &SpanKeys) {
        let cuts = self.0.entry(span.prefix.clone()).or_default();
        let (mut lo, mut hi) = (span.lo.clone(), span.hi.clone());
        if let Some((start, end)) = cuts.range(..=lo.clone()).next_back() {
            if *end >= lo {
                lo = start.clone();
            }
        }
        while let Some((start, end)) = cuts.range(lo.clone()..=hi.clone()).next() {
            hi = hi.max(end.clone());
            let start = start.clone();
            cuts.remove(&start);
        }
        cuts.insert(lo, hi);
    }

    pub(crate) fn intersects(&self, span: &SpanKeys) -> bool {
        self.0
            .get(&span.prefix)
            .and_then(|cuts| {
                cuts.range::<[u8], _>((Bound::Unbounded, Bound::Excluded(span.hi.as_slice())))
                    .next_back()
            })
            .is_some_and(|(_, end)| *end > span.lo)
    }

    pub(super) fn contains(&self, prefix: &[u8], at: &[u8]) -> bool {
        self.0
            .get(prefix)
            .and_then(|cuts| {
                cuts.range::<[u8], _>((Bound::Unbounded, Bound::Included(at)))
                    .next_back()
            })
            .is_some_and(|(_, end)| at < end.as_slice())
    }
}
