use super::Node;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub requests: usize,
    pub hits: usize,
    pub settled_hits: usize,
    pub distinct_keys: usize,
    pub computed: usize,
    pub dry_allocations: usize,
    pub measurements: usize,
    pub text_calls: usize,
    pub evaluations: usize,
    pub computed_evaluations: usize,
    pub wrap_visits: usize,
    pub child_visits: usize,
    pub grid: super::GridWork,
}

#[derive(Debug, Default)]
pub struct Work(pub BTreeMap<String, Counts>);

impl Work {
    pub(super) fn node(&mut self, node: &Node) -> &mut Counts {
        self.0.entry(node.id.clone()).or_default()
    }

    pub fn at(&self, node: &Node) -> Counts {
        self.0.get(&node.id).copied().unwrap_or_default()
    }
}
