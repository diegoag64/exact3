//! The scope views index eligible sources by rank and structural position.

use crate::{order::Order, Key, Scope};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Path {
    pub(crate) root: Key,
    pub(crate) edges: Vec<u32>,
}

impl Path {
    pub(crate) fn is_within(&self, prefix: &Self) -> bool {
        self.root == prefix.root && self.edges.starts_with(&prefix.edges)
    }
}

type Ranked = (i64, Path, Key);

struct Source {
    ranked: Ranked,
    scope: Option<Key>,
}

#[derive(Default)]
pub(crate) struct Ranks {
    sources: BTreeMap<Path, Key>,
    nodes: BTreeMap<Key, Source>,
    scopes: BTreeMap<Key, Order<Ranked>>,
}

#[derive(Default)]
pub(crate) struct Work {
    #[cfg(debug_assertions)]
    pub(crate) counts: [usize; 4],
}

impl Work {
    #[inline(always)]
    pub(crate) fn receipts(&mut self, _count: usize) {
        #[cfg(debug_assertions)]
        {
            self.counts[0] += _count;
        }
    }

    #[inline(always)]
    pub(crate) fn edge(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counts[3] += 1;
        }
    }

    #[inline(always)]
    fn interval(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counts[1] += 1;
        }
    }

    #[inline(always)]
    fn index(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counts[2] += 1;
        }
    }
}

impl Ranks {
    pub(crate) fn count(&self, root: Key) -> u32 {
        self.scopes.get(&root).map_or(0, Order::len)
    }

    pub(crate) fn value(&self, key: Key) -> i64 {
        self.nodes.get(&key).map_or(0, |source| source.ranked.0)
    }

    pub(crate) fn at(&self, scope: Scope, slot: u32) -> Option<Key> {
        self.scopes.get(&scope.root)?.at(slot).map(|entry| entry.2)
    }

    pub(crate) fn position(&self, scope: Scope, key: Key) -> Option<u32> {
        self.scopes.get(&scope.root)?.position(&self.nodes.get(&key)?.ranked)
    }

    pub(crate) fn affected(&self, prefix: &Path, keys: &mut BTreeSet<Key>, work: &mut Work) {
        work.interval();
        keys.extend(
            self.sources
                .range(prefix.clone()..)
                .take_while(|(path, _)| path.is_within(prefix))
                .map(|(_, key)| *key),
        );
    }

    pub(crate) fn change_value(&mut self, key: Key, value: i64, work: &mut Work) -> bool {
        let Some(source) = self.nodes.get_mut(&key).filter(|_| value > 0) else { return false };
        let order = source.scope.and_then(|root| self.scopes.get_mut(&root));
        if let Some(order) = order {
            order.remove(&source.ranked);
            source.ranked.0 = value;
            order.insert(source.ranked.clone());
        } else {
            source.ranked.0 = value;
        }
        work.index();
        true
    }

    pub(crate) fn remove(&mut self, key: Key, work: &mut Work) -> i64 {
        let Some(Source { ranked, scope }) = self.nodes.remove(&key) else { return 0 };
        self.sources.remove(&ranked.1);
        work.index();
        if let Some(root) = scope {
            let entries = self.scopes.get_mut(&root).expect("rank names its retained scope");
            entries.remove(&ranked);
            work.index();
            if entries.len() == 0 {
                self.scopes.remove(&root);
            }
        }
        ranked.0
    }

    pub(crate) fn insert(
        &mut self,
        key: Key,
        value: i64,
        path: Path,
        scope: Option<Key>,
        work: &mut Work,
    ) {
        self.sources.insert(path.clone(), key);
        work.index();
        let ranked = (value, path, key);
        if let Some(root) = scope {
            self.scopes.entry(root).or_default().insert(ranked.clone());
            work.index();
        }
        self.nodes.insert(key, Source { ranked, scope });
    }
}
