//! Flat control runs and target heaps, built once for each bindings table.
use crate::bindings::{Bindings, EntryKind};
use exact_game_core::{data::shared_sort_by, Player};

#[derive(Clone, Debug)]
pub(super) struct Target {
    pub player: Player,
    pub name: String,
    pub action: bool,
    pub value: [f32; 2],
    first: usize,
    end: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Index {
    channels: Vec<(Player, u16, usize)>,
    pub targets: Vec<Target>,
    of: Vec<usize>,
    values: Vec<[f32; 2]>,
    heap: Vec<usize>,
    positions: Vec<usize>,
}

impl Index {
    pub fn new(bindings: &Bindings) -> Self {
        let entries = &bindings.entries;
        let mut out = Self {
            heap: (0..entries.len()).collect(),
            of: vec![0; entries.len()],
            values: vec![[0.0; 2]; entries.len()],
            positions: vec![0; entries.len()],
            ..Self::default()
        };
        let key = |i: usize| (entries[i].0, &entries[i].1);
        shared_sort_by(&mut out.heap, |&a, &b| (key(a), a).cmp(&(key(b), b)));
        for run in out.heap.chunk_by(|&a, &b| key(a) == key(b)) {
            let e = &entries[run[0]];
            let first = out.targets.last().map_or(0, |t| t.end);
            for (offset, &i) in run.iter().enumerate() {
                out.of[i] = out.targets.len();
                out.positions[i] = first + offset;
                out.channels
                    .extend(entries[i].2.channels().map(|c| (e.0, c, i)));
            }
            out.targets.push(Target {
                player: e.0,
                name: e.1.clone(),
                action: matches!(e.2, EntryKind::Action(_)),
                value: [0.0; 2],
                first,
                end: first + run.len(),
            });
        }
        shared_sort_by(&mut out.channels, |a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        out
    }
    pub fn binding(&self, player: Player, channel: u16) -> Option<usize> {
        self.channels
            .binary_search_by(|(p, c, _)| (*p, *c).cmp(&(player, channel)))
            .ok()
            .map(|at| self.channels[at].2)
    }
    pub fn bound_target(&self, binding: usize) -> &Target {
        &self.targets[self.of[binding]]
    }
    pub fn target(&self, player: Player, name: &str) -> Option<usize> {
        self.targets
            .binary_search_by(|t| (t.player, t.name.as_str()).cmp(&(player, name)))
            .ok()
    }
    fn better(&self, a: usize, b: usize) -> bool {
        let magnitude = |i: usize| {
            let [x, y] = self.values[i];
            (x * x + y * y).to_bits()
        };
        magnitude(a) > magnitude(b) || (magnitude(a) == magnitude(b) && a < b)
    }
    fn swap(&mut self, a: usize, b: usize) {
        self.heap.swap(a, b);
        self.positions[self.heap[a]] = a;
        self.positions[self.heap[b]] = b;
    }
    pub fn update(&mut self, binding: usize, value: [f32; 2]) -> usize {
        let target = self.of[binding];
        let (first, end) = (self.targets[target].first, self.targets[target].end);
        self.values[binding] = value;
        let mut at = self.positions[binding];
        while at > first {
            let parent = first + (at - first - 1) / 2;
            if !self.better(binding, self.heap[parent]) {
                break;
            }
            self.swap(at, parent);
            at = parent;
        }
        loop {
            let child = first + 2 * (at - first) + 1;
            if child >= end {
                break;
            }
            let child = child
                + usize::from(
                    child + 1 < end && self.better(self.heap[child + 1], self.heap[child]),
                );
            if !self.better(self.heap[child], binding) {
                break;
            }
            self.swap(at, child);
            at = child;
        }
        target
    }

    pub fn value(&self, target: usize) -> [f32; 2] {
        self.values[self.heap[self.targets[target].first]]
    }
}
