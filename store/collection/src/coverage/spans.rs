use super::SpanKeys;
use exact_collection_api::ordered::Map;
use exact_store_api::Bound;

#[derive(Default)]
pub(crate) struct Spans(Map<Vec<u8>, Intervals>);
type Intervals = Map<Vec<u8>, Vec<u8>>;

impl Spans {
    pub(crate) fn add(&mut self, span: &SpanKeys) {
        let cuts = self.0.get_or_insert(span.prefix.clone(), Intervals::new);
        let (mut lo, mut hi) = (span.lo.clone(), span.hi.clone());
        if let Some((start, end)) = cuts
            .range((Bound::Unbounded, Bound::Included(lo.as_slice())))
            .next_back()
        {
            if *end >= lo {
                lo = start.clone();
            }
        }
        loop {
            let next = cuts
                .range((
                    Bound::Included(lo.as_slice()),
                    Bound::Included(hi.as_slice()),
                ))
                .next()
                .map(|(start, end)| (start.clone(), end.clone()));
            let Some((start, end)) = next else { break };
            hi = hi.max(end);
            cuts.remove(&start);
        }
        cuts.insert(lo, hi);
    }

    pub(crate) fn intersects(&self, span: &SpanKeys) -> bool {
        self.0
            .get(&span.prefix)
            .and_then(|cuts| {
                cuts.range::<[u8]>((Bound::Unbounded, Bound::Excluded(span.hi.as_slice())))
                    .next_back()
            })
            .is_some_and(|(_, end)| *end > span.lo)
    }

    pub(super) fn contains(&self, prefix: &[u8], at: &[u8]) -> bool {
        self.0
            .get(prefix)
            .and_then(|cuts| {
                cuts.range::<[u8]>((Bound::Unbounded, Bound::Included(at)))
                    .next_back()
            })
            .is_some_and(|(_, end)| at < end.as_slice())
    }
}
