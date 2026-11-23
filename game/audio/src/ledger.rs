//! A history's one-shots, by key, as a host sent them and as a player started them.
use crate::Fault;
use exact_game_core::{CueKey, Entity};

/// The keys a ledger holds at most.
pub const LEDGER: usize = 4096;

/// A history's one-shots, by key (LLP 1183.000 F2): the least [`LEDGER`] keys it was
/// given, in key order, and a count of the rest. Two ledgers given one history's keys,
/// in any order, hold the same keys and count the same rest, so "each cue once" is
/// claimed for the keys held and the rest are counted. It allocates nothing after
/// [`Ledger::new`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    keys: Vec<CueKey>,
    beyond: u64,
    words: Vec<u64>,
    seed: Option<Fault>,
}

impl Ledger {
    pub fn new() -> Ledger {
        Ledger {
            keys: Vec::with_capacity(LEDGER),
            words: Vec::with_capacity(5 * LEDGER),
            ..Ledger::default()
        }
    }

    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn seeded(seed: Fault) -> Ledger {
        let seed = Some(seed);
        Ledger {
            seed,
            ..Ledger::new()
        }
    }

    pub fn push(&mut self, mut key: CueKey) {
        if cfg!(debug_assertions) && self.seed == Some(Fault::LedgerAliasesSource) {
            let first = Entity {
                index: 0,
                generation: 0,
            };
            key.source = key.source.filter(|e| *e != first);
        }
        let at = self.keys.partition_point(|k| *k <= key);
        if self.keys.len() == LEDGER {
            self.beyond += 1;
            if at == LEDGER {
                return;
            }
            self.keys.pop();
        }
        self.keys.insert(at, key);
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.beyond = 0;
    }

    /// The keys held, in key order.
    pub fn keys(&self) -> &[CueKey] {
        &self.keys
    }

    /// The keys given past the [`LEDGER`] held.
    pub fn beyond(&self) -> u64 {
        self.beyond
    }

    /// The keys as a host reads them, five words a key: its tick, its kind, one if it
    /// has a source, the source's `index << 32 | generation`, and its place `n`.
    pub fn words(&mut self) -> &[u64] {
        self.words.clear();
        for k in &self.keys {
            let source = k
                .source
                .map_or(0, |e| (e.index as u64) << 32 | e.generation as u64);
            let placed = k.source.is_some() as u64;
            self.words
                .extend_from_slice(&[k.tick.0, k.kind, placed, source, k.n as u64]);
        }
        &self.words
    }
}
