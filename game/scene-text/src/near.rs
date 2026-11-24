//! The nearest name (LLP 1183.004 K13): the candidate at the least edit distance,
//! at most two edits, ties broken by name order. What nearest names cost a check
//! is bounded in proportion to its text: past the budget a refusal names none.

use crate::{Seed, Seeds, ROWS_HELD};
use std::cell::Cell;

/// Character comparisons nearest names may make for each byte a check reads,
/// and for the description's own names whatever the text.
pub const NEAR_PER_BYTE: u64 = 64;
const NEAR_FLOOR: u64 = 1 << 16;

/// What a check's lookups have cost: probes of keys and names, and the budget of
/// nearest names, what is left of it and what it has spent; and the bytes its
/// values hold, against [`ROWS_HELD`]. One for a check.
pub(crate) struct Near {
    seeds: Seeds,
    probes: Cell<u64>,
    held: Cell<u64>,
    left: Cell<u64>,
    spent: Cell<u64>,
}

impl Near {
    /// The budget for a check of `bytes` of text.
    pub(crate) fn new(bytes: u64, seeds: Seeds) -> Near {
        let budget = NEAR_PER_BYTE
            .saturating_mul(bytes)
            .saturating_add(NEAR_FLOOR);
        Near {
            seeds,
            probes: Cell::new(0),
            held: Cell::new(0),
            left: Cell::new(budget),
            spent: Cell::new(0),
        }
    }

    pub(crate) fn has(&self, seed: Seed) -> bool {
        self.seeds.has(seed)
    }

    /// Counts `n` probes of a key or a name.
    pub(crate) fn probe(&self, n: u64) {
        self.probes.set(self.probes.get() + n);
    }

    pub(crate) fn probes(&self) -> u64 {
        self.probes.get()
    }

    /// Charges `n` bytes a value writes; false, and nothing charged, past
    /// [`ROWS_HELD`].
    pub(crate) fn hold(&self, n: u64) -> bool {
        let held = self.held.get() + n;
        let within = held <= ROWS_HELD || self.seeds.has(Seed::RowsUnbounded);
        self.held.set([self.held.get(), held][within as usize]);
        within
    }

    /// Returns what a refused value was charged; and what is held.
    pub(crate) fn release(&self, n: u64) -> u64 {
        self.held.set(self.held.get() - n);
        self.held.get()
    }

    /// The character comparisons nearest names have made.
    pub(crate) fn spent(&self) -> u64 {
        self.spent.get()
    }

    /// Takes `n` from the budget; false, and nothing taken, past it.
    fn take(&self, n: u64) -> bool {
        self.spent.set(self.spent.get() + n);
        if self.seeds.has(Seed::NearUnbounded) {
            return true;
        }
        match self.left.get().checked_sub(n) {
            Some(left) => {
                self.left.set(left);
                true
            }
            None => {
                self.left.set(0);
                false
            }
        }
    }
}

/// The nearest of `candidates` to `word`, or none past two edits, or none once
/// the check's budget is spent: each candidate costs one, and one whose length
/// is within two of the word's the product of their lengths, each plus one. A
/// name a refusal offers is ASCII (K2), so its bytes are its characters.
pub(crate) fn nearest<'a>(
    word: &str,
    candidates: impl IntoIterator<Item = &'a str>,
    near: &Near,
) -> Option<String> {
    let most = match near.has(Seed::NearPastTwo) {
        true => usize::MAX,
        false => 2,
    };
    let len = word.len();
    let mut best: Option<(usize, &str)> = None;
    for c in candidates {
        let other = c.len();
        let close = len.abs_diff(other) <= most;
        let cost = 1 + close as u64 * (len as u64 + 1) * (other as u64 + 1);
        if !near.take(cost) {
            return None;
        }
        if !close {
            continue;
        }
        let d = distance(word, c);
        if d <= most && best.is_none_or(|b| (d, c) < b) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| c.to_string())
}

/// `one of `a`, `b`` naming at most eight of `total` items, and how many more.
pub(crate) fn some_of(items: impl Iterator<Item = String>, total: usize) -> String {
    let shown: Vec<String> = items.take(8).collect();
    match total > shown.len() {
        true => format!(
            "one of {}, and {} more",
            shown.join(", "),
            total - shown.len()
        ),
        false => format!("one of {}", shown.join(", ")),
    }
}

/// Insertions, deletions and substitutions of characters that turn `a` into `b`.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let here = row[j + 1];
            row[j + 1] = (prev + (x != *y) as usize).min(row[j] + 1).min(here + 1);
            prev = here;
        }
    }
    row[b.len()]
}
