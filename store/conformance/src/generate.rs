use exact_store_api::{Bound, Durability, Operation, Range, MAX_KEY_BYTES};

pub(crate) enum Step<'a> {
    Commit(Vec<Operation>, Durability),
    Get(&'a [u8]),
    Many(Vec<&'a [u8]>),
    Range(Range<'a>, usize),
    Space,
    Maintain,
    Takeover(Vec<Operation>),
}

pub(crate) struct Generator {
    state: u64,
    keys: Vec<Vec<u8>>,
}

impl Generator {
    pub(crate) fn new(seed: u64) -> Self {
        let mut generator = Self {
            state: seed,
            keys: Vec::new(),
        };
        generator.keys = vec![
            vec![0],
            vec![0, 0],
            vec![255],
            vec![255; MAX_KEY_BYTES],
            vec![255, 0],
        ];
        for _ in 0..16 {
            let len = 2 + generator.pick(6);
            let key = (0..len)
                .map(|_| [0, 255, 1, 128][generator.pick(4)])
                .collect();
            generator.keys.push(key);
        }
        generator.keys.extend((0..=u8::MAX).map(|byte| vec![byte]));
        generator
    }

    pub(crate) fn next(&mut self, step: usize) -> Step<'_> {
        if step == 0 {
            let page = self.pick(256);
            let long = (page + 1 + self.pick(255)) % 256;
            let mut batch: Vec<_> = self
                .keys
                .clone()
                .into_iter()
                .map(|key| Operation::Put(key, self.value(4)))
                .collect();
            batch.push(Operation::Put(vec![page as u8], self.value(5_003)));
            batch.push(Operation::Put(vec![long as u8], self.value(99_987)));
            return Step::Commit(batch, Durability::Strict);
        }
        if step == 1 {
            return Step::Many(self.keys.iter().rev().map(Vec::as_slice).collect());
        }
        if step % 64 == 31 {
            return Step::Maintain;
        }
        if step % 64 == 63 {
            // These keys are outside the ordinary input pool and unique to this takeover.
            return Step::Takeover(
                (0..2)
                    .map(|choice| {
                        let mut key = vec![128; 12];
                        key.extend_from_slice(&step.to_be_bytes());
                        key.push(choice);
                        Operation::Put(key, self.value(4))
                    })
                    .collect(),
            );
        }
        match self.pick(8) {
            0..=2 => {
                let mut operations = Vec::new();
                let count = 1 + self.pick(5);
                for _ in 0..count {
                    let index = self.key_index();
                    let key = self.keys[index].clone();
                    if self.pick(3) == 0 {
                        operations.push(Operation::Delete(key));
                    } else {
                        let len = self.pick(8);
                        operations.push(Operation::Put(key, self.value(len)));
                    }
                }
                if self.pick(4) == 0 {
                    let key = match &operations[0] {
                        Operation::Put(key, _) | Operation::Delete(key) => key.clone(),
                    };
                    operations.push(Operation::Put(key, self.value(4)));
                }
                let durability = if self.pick(32) == 0 {
                    Durability::Strict
                } else {
                    Durability::Relaxed
                };
                Step::Commit(operations, durability)
            }
            3 => {
                let index = self.key_index();
                Step::Get(&self.keys[index])
            }
            4 => {
                let indices: Vec<_> = (0..self.pick(8)).map(|_| self.key_index()).collect();
                Step::Many(
                    indices
                        .iter()
                        .map(|&index| self.keys[index].as_slice())
                        .collect(),
                )
            }
            5 | 6 => {
                let (lo_kind, hi_kind) = (self.pick(3), self.pick(3));
                let (lo, hi) = (self.key_index(), self.key_index());
                let limit = self.pick(10);
                let reverse = self.pick(2) == 1;
                let visit_limit = if self.pick(4) == 0 {
                    1 + self.pick(4)
                } else {
                    usize::MAX
                };
                let bound = |kind, index: usize| match kind {
                    0 => Bound::Unbounded,
                    1 => Bound::Included(self.keys[index].as_slice()),
                    _ => Bound::Excluded(self.keys[index].as_slice()),
                };
                Step::Range(
                    Range {
                        lo: bound(lo_kind, lo),
                        hi: bound(hi_kind, hi),
                        limit,
                        reverse,
                    },
                    visit_limit,
                )
            }
            _ => Step::Space,
        }
    }

    fn value(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.pick(256) as u8).collect()
    }

    fn key_index(&mut self) -> usize {
        if self.pick(4) == 0 {
            self.pick(self.keys.len() - 256)
        } else {
            self.pick(self.keys.len())
        }
    }

    fn pick(&mut self, len: usize) -> usize {
        // SplitMix64, including a well-defined stream for seed zero.
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        let mut word = self.state;
        word = (word ^ (word >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        word = (word ^ (word >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((word ^ (word >> 31)) % len as u64) as usize
    }
}
