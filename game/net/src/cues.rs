use exact_game_core::{Cue, CueKey, Tick};
use exact_game_data::{Hasher, KeyMap};

/// Host-side audio action emitted when reconciling speculative cues across rollbacks.
#[derive(Clone, Debug, PartialEq)]
pub enum CueAction {
    Play(Cue),
    Cancel(CueKey),
}

/// Reconciles speculative cues across rollback re-simulations by `(CueKey, payload_hash)`.
/// Never retracts confirmed cues and suppresses duplicate delivery when confirmation catches up.
#[derive(Default)]
pub struct CueReconciler {
    /// Active speculative cues keyed by packed `(tick, kind, n)` hash -> `(CueKey, payload_hash, tick)`.
    active: Vec<(CueKey, u64, Tick)>,
    confirmed_keys: KeyMap<u64, u64>,
    key_only_fault: bool,
}

impl CueReconciler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seeded fault for acceptance tests: matches only `CueKey` and ignores payload hash changes.
    pub fn with_key_only_fault(mut self) -> Self {
        self.key_only_fault = true;
        self
    }

    /// Canonical FNV/Hasher digest of a cue's encoded payload bytes.
    pub fn payload_hash(cue: &Cue) -> u64 {
        let mut h = Hasher::new();
        h.bytes(&cue.payload);
        h.finish()
    }

    fn key_id(key: CueKey) -> u64 {
        let mut h = Hasher::new();
        h.u64(key.tick.0);
        h.u64(key.kind);
        h.u64(u64::from(key.n));
        if let Some(e) = key.source {
            h.u64(u64::from(e.index));
            h.u64(u64::from(e.generation));
        }
        h.finish()
    }

    /// Diffs the latest speculative `pending` cues (for ticks `> confirmed_through`
    /// and `< frontier`) against what is currently playing, returning the exact
    /// cancels and plays needed.
    pub fn reconcile(
        &mut self,
        pending: &[Cue],
        confirmed_through: Tick,
        frontier: Tick,
    ) -> Vec<CueAction> {
        let mut next: Vec<(CueKey, u64, Cue)> = Vec::new();
        for cue in pending {
            if cue.key.tick > confirmed_through && cue.key.tick < frontier {
                next.push((cue.key, Self::payload_hash(cue), cue.clone()));
            }
        }

        let mut actions = Vec::new();
        // 1. Cancel any previously active speculative cue missing or payload-changed (or past shrunk frontier).
        for &(old_key, old_hash, old_tick) in &self.active {
            if old_tick <= confirmed_through {
                continue;
            }
            if old_tick >= frontier {
                actions.push(CueAction::Cancel(old_key));
                continue;
            }
            match next.iter().find(|(k, _, _)| *k == old_key) {
                None => actions.push(CueAction::Cancel(old_key)),
                Some((_, new_hash, _)) if !self.key_only_fault && *new_hash != old_hash => {
                    actions.push(CueAction::Cancel(old_key));
                }
                Some(_) => {}
            }
        }

        // 2. Play any new speculative cue or cue whose payload changed.
        for (new_key, new_hash, cue) in &next {
            let unchanged = self
                .active
                .iter()
                .any(|&(k, h, _)| k == *new_key && (self.key_only_fault || h == *new_hash));
            if !unchanged {
                actions.push(CueAction::Play(cue.clone()));
            }
        }

        self.active = next.into_iter().map(|(k, h, _)| (k, h, k.tick)).collect();
        actions
    }

    /// Filters confirmed delivered cues so cues already played speculatively
    /// with identical payload are not double-fired, and prunes state `<= confirmed_through`.
    pub fn filter_confirmed(
        &mut self,
        confirmed_cues: &[Cue],
        confirmed_through: Tick,
    ) -> Vec<Cue> {
        let mut out = Vec::new();
        for cue in confirmed_cues {
            let ph = Self::payload_hash(cue);
            let already = self
                .active
                .iter()
                .any(|&(k, h, _)| k == cue.key && (self.key_only_fault || h == ph));
            if !already {
                out.push(cue.clone());
            }
            self.confirmed_keys.set(Self::key_id(cue.key), ph);
        }
        self.active.retain(|(_, _, t)| *t > confirmed_through);
        out
    }
}
