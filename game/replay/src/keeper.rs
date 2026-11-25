use exact_game_core::{Checkpoint, Tick};

/// Checkpoints on a spacing from a start, at most `cap` of them. When one more would be
/// kept, the spacing doubles and each checkpoint off a multiple of it is released; the
/// start's is always kept. A replay's cap is [`crate::CHECKPOINT_CAP`], a history's
/// [`crate::HISTORY_CAP`].
pub(crate) struct Keeper {
    /// Kept checkpoints in tick order, each once; the start's is first.
    pub(crate) list: Vec<(Tick, Checkpoint)>,
    /// Ticks between kept checkpoints, doubled at each release.
    pub(crate) spacing: u64,
    start: u64,
    cap: usize,
    /// Whether the cap releases checkpoints. A keeper that does not keeps its first
    /// spacing however many it holds, as a reduction's does (LLP 1183.008.001 I3).
    pub(crate) thins: bool,
}

impl Keeper {
    pub(crate) fn new(start: Tick, first: Checkpoint, spacing: u64, cap: usize) -> Self {
        Self {
            list: vec![(start, first)],
            spacing,
            start: start.0,
            cap,
            thins: true,
        }
    }
    /// Whether a checkpoint at `tick` is on the spacing.
    pub(crate) fn due(&self, tick: Tick) -> bool {
        (tick.0 - self.start).is_multiple_of(self.spacing)
    }
    /// Where a checkpoint at `tick` is kept, or where it would be.
    pub(crate) fn find(&self, tick: Tick) -> Result<usize, usize> {
        self.list.binary_search_by_key(&tick, |(t, _)| *t)
    }
    /// The last checkpoint at or before `target`; the start's where none later is.
    pub(crate) fn before(&self, target: Tick) -> &(Tick, Checkpoint) {
        let at = self.list.partition_point(|(t, _)| *t <= target);
        &self.list[at.saturating_sub(1)]
    }
    /// Keeps a checkpoint at its place, then releases checkpoints by the cap's rule.
    pub(crate) fn keep(&mut self, at: usize, tick: Tick, checkpoint: Checkpoint) {
        self.list.insert(at, (tick, checkpoint));
        while self.list.len() > self.cap && self.thins {
            self.spacing = self.spacing.saturating_mul(2);
            let (spacing, start) = (self.spacing, self.start);
            self.list
                .retain(|(t, _)| (t.0 - start).is_multiple_of(spacing));
        }
    }
    /// Keeps a checkpoint at `tick` if it is on the spacing and none is kept there.
    pub(crate) fn offer(&mut self, tick: Tick, checkpoint: impl FnOnce() -> Checkpoint) {
        if self.due(tick) {
            if let Err(at) = self.find(tick) {
                self.keep(at, tick, checkpoint());
            }
        }
    }
}
