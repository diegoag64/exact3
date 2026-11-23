use crate::{
    capsule::{error, schema, shapes},
    fault, Capsule, Error, Frame, Header, Record,
};
use exact_game_core::{InputRecording, Lifetime, Sim, Tick};
use std::collections::BTreeMap;

/// Appends only confirmed ticks. Ordinary callers observe after each step;
/// a rollback driver supplies its retained post-tick state on confirmation.
pub struct Recorder {
    pub(crate) capsule: Capsule,
    pub(crate) seen: usize,
    chain: u64,
    _recording: InputRecording,
    lifetime: Lifetime,
    #[cfg(test)]
    pub(crate) fault: crate::Fault,
}
impl Recorder {
    pub fn start(sim: &Sim, hash_every: u64) -> Self {
        assert!(hash_every > 0, "use a nonzero recording interval");
        assert!(
            hash_every <= crate::capsule::HASH_INTERVAL_CEILING,
            "use a recording interval of at most 64 ticks: a capsule with a longer one is refused"
        );
        let save = sim.save();
        let info = Sim::inspect(&save).expect("core save reader reads core output");
        Self {
            capsule: Capsule {
                #[cfg(test)]
                fault: crate::Fault::None,
                header: Header {
                    identity: info.identity,
                    schema: schema(&info.description),
                    input_shapes: shapes(&info.description),
                    tick_rate: info.description.tick_rate,
                    seed: info.seed,
                    chance: info.description.chance,
                    initial_arguments: info.arguments,
                    start_tick: info.tick,
                    end_tick: info.tick,
                    hash_every,
                    checkpoint_every: 0,
                    chain_version: 1,
                },
                starting_save: Some(save),
                records: vec![],
                checkpoints: BTreeMap::new(),
                original: None,
            },
            seen: 0,
            chain: 0,
            _recording: sim.record_inputs(),
            lifetime: sim.lifetime().clone(),
            #[cfg(test)]
            fault: crate::Fault::None,
        }
    }
    /// Refuses skipped observations, speculative ticks and a different history.
    pub fn observe(&mut self, sim: &Sim) -> Result<(), Error> {
        if *sim.lifetime() != self.lifetime {
            return Err(error(
                "recorder belongs to another history; start a new recorder",
            ));
        }
        if sim.tick() == self.capsule.end_tick() {
            return Ok(());
        }
        if sim.confirmed_through() != sim.tick().0.checked_sub(1).map(Tick)
            && !fault!(self, RecordUnconfirmed)
        {
            return Err(error(
                "observe requires confirmation; use the rollback recorder",
            ));
        }
        let tick = self.capsule.end_tick();
        let mut frames: Vec<Frame> = Vec::new();
        for (queued, e) in sim
            .inputs_queued(self.seen)
            .or_else(|e| {
                if fault!(self, StaleCursor) {
                    Err(e)
                } else {
                    sim.inputs_queued(0)
                }
            })
            .map_err(error)?
        {
            if queued != tick {
                return Err(error(
                    "observe each confirmed tick; an enqueue tick was skipped",
                ));
            }
            let ordinal = frames.len() as u64;
            let frame = match crate::events::category(&e) {
                21 => Frame::Arguments {
                    tick,
                    ordinal,
                    events: vec![],
                },
                22 => Frame::Messages {
                    tick,
                    ordinal,
                    events: vec![],
                },
                _ => Frame::Player {
                    tick,
                    ordinal,
                    player: e.player,
                    events: vec![],
                },
            };
            if frames.last().is_none_or(|last| last.tag() != frame.tag()) {
                frames.push(frame);
            }
            match frames.last_mut().expect("frame for event") {
                Frame::Arguments { events, .. }
                | Frame::Messages { events, .. }
                | Frame::Player { events, .. } => events.push(e.clone()),
            }
        }
        if fault!(self, ReorderRecording) {
            frames.sort_by_key(Frame::tag);
            for (i, f) in frames.iter_mut().enumerate() {
                match f {
                    Frame::Arguments { ordinal, .. }
                    | Frame::Messages { ordinal, .. }
                    | Frame::Player { ordinal, .. } => *ordinal = i as u64,
                }
            }
        }
        self.append(frames, sim)?;
        if sim.confirmed_through().is_some_and(|t| t >= tick) {
            sim.release_inputs(tick);
        }
        self.seen = sim.input_cursor();
        Ok(())
    }
    pub(crate) fn append(&mut self, mut frames: Vec<Frame>, state: &Sim) -> Result<(), Error> {
        let tick = self.capsule.end_tick();
        if state.tick().0.checked_sub(1) != Some(tick.0) {
            return Err(error("record one confirmed tick at a time"));
        }
        if fault!(self, DropArguments) {
            frames.retain(|f| !matches!(f, Frame::Arguments { .. }));
        }
        if fault!(self, DropMessages) {
            frames.retain(|f| !matches!(f, Frame::Messages { .. }));
        }
        if fault!(self, QueueAtTarget) {
            frames.retain(|f| f.events().iter().all(|e| e.at == tick));
        }
        let interval = (state.tick().0 - self.capsule.header.start_tick.0)
            .is_multiple_of(self.capsule.header.hash_every);
        let mut r = Record {
            tick,
            frames,
            hash: interval.then(|| state.hash()),
            emitted: interval.then(|| state.emitted_digest()),
            chain: 0,
        };
        self.chain = r.chained(self.chain);
        if interval {
            r.chain = self.chain;
        }
        if interval || !r.frames.is_empty() || fault!(self, DenseTicks) {
            self.capsule.records.push(r);
        }
        self.capsule.header.end_tick = state.tick();
        let spacing = self.capsule.header.checkpoint_every;
        let spacing = if fault!(self, AlwaysCheckpoint) {
            64
        } else {
            spacing
        };
        if spacing > 0
            && (state.tick().0 - self.capsule.header.start_tick.0).is_multiple_of(spacing)
        {
            self.capsule.checkpoints.insert(state.tick(), state.save());
        }
        Ok(())
    }
    /// Enables optional saves at this spacing; zero disables them (the default).
    pub fn checkpoints_every(&mut self, ticks: u64) {
        assert!(
            ticks == 0 || ticks.is_multiple_of(self.capsule.header.hash_every),
            "checkpoint spacing must be a multiple of the hash interval"
        );
        self.capsule.header.checkpoint_every = ticks;
    }
    pub fn finish(self) -> Capsule {
        self.capsule
    }
}
