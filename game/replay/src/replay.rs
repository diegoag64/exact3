use crate::{
    capsule::{error, schema, shapes},
    fault, Capsule, Error, Recorder,
};
use exact_game_core::{
    Checkpoint, Delivery, Game, Identity, LoadError, Outbound, Policy, Sim, Tick,
};
use std::collections::BTreeMap;

/// Playback retains validated checkpoints at 64-tick boundaries.
pub const CHECKPOINT_INTERVAL: u64 = 64;
#[derive(Default)]
pub(crate) struct OpenOptions {
    #[cfg(test)]
    pub fault: crate::Fault,
}

/// Runs a capsule's recorded input without trusting its recorded hashes and
/// records the observed run. A divergence search can compare the two capsules.
pub fn replay_recording<G: Game>(capsule: &Capsule, identity: Identity) -> Result<Capsule, Error> {
    let mut replay = Replay::open::<G>(capsule, identity)?;
    let mut recorder = Recorder::start(&replay.sim, 1);
    while replay.sim.tick() < capsule.end_tick() {
        let record = capsule.record(replay.sim.tick());
        for frame in record.frames {
            for event in frame.events() {
                replay.sim.input(event.clone()).map_err(error)?;
            }
        }
        replay.sim.step(1);
        recorder.observe(&replay.sim)?;
    }
    Ok(recorder.finish())
}

/// Playback owns its mutations. A backward seek opens a new history; a new
/// Delivery receives captured, undelivered output once, including earlier ticks.
pub struct Replay {
    pub(crate) capsule: Capsule,
    sim: Sim,
    checkpoints: BTreeMap<Tick, Checkpoint>,
    load: fn(&[u8]) -> Result<Sim, LoadError>,
    pub(crate) ticks_stepped: u64,
    pub(crate) ticks_folded: u64,
    halted: Option<Error>,
    good: Checkpoint,
    #[cfg(test)]
    pub(crate) fault: crate::Fault,
}
impl Replay {
    /// Refuses the running build's identity, schema, input shape, chance or rate
    /// mismatch, and every invalid argument payload, before loading any state.
    pub fn open<G: Game>(capsule: &Capsule, identity: Identity) -> Result<Self, Error> {
        Self::open_with::<G>(capsule, identity, OpenOptions::default())
    }
    pub(crate) fn open_with<G: Game>(
        capsule: &Capsule,
        identity: Identity,
        _options: OpenOptions,
    ) -> Result<Self, Error> {
        let h = &capsule.header;
        let d = Sim::describe::<G>();
        if h.identity != identity && !fault!(_options, IgnoreIdentity) {
            return Err(error(
                "capsule identity differs from the running build; use the recorded build",
            ));
        }
        if h.schema != schema(&d) && !fault!(_options, IgnoreSchema) {
            return Err(error("capsule schema differs; use the recorded schema"));
        }
        if h.input_shapes != shapes(&d) && !fault!(_options, IgnoreShapes) {
            return Err(error(
                "capsule input shapes differ; use the recorded input codec",
            ));
        }
        if h.chance != d.chance && !fault!(_options, IgnoreChance) {
            return Err(error("capsule chance id differs; use the recorded mix"));
        }
        if h.tick_rate != d.tick_rate && !fault!(_options, IgnoreRate) {
            return Err(error("capsule rate differs; use the recorded registration"));
        }
        let args = exact_game_data::decode::<G::Args>(&h.initial_arguments).map_err(error)?;
        for bytes in capsule
            .starting_save
            .iter()
            .chain(capsule.checkpoints.values())
        {
            let saved = Sim::inspect(bytes).map_err(error)?;
            if saved.identity != identity && !fault!(_options, IgnoreIdentity) {
                return Err(error(
                    "saved checkpoint identity differs from the running build",
                ));
            }
            if (schema(&saved.description) != h.schema && !fault!(_options, IgnoreSchema))
                || (saved.description.tick_rate != h.tick_rate && !fault!(_options, IgnoreRate))
            {
                return Err(error("saved checkpoint schema or rate differs"));
            }
            if saved.tick == h.start_tick
                && saved.arguments != h.initial_arguments
                && !fault!(_options, IgnoreStartingArguments)
            {
                return Err(error(
                    "starting arguments differ from the header; use the matching starting save",
                ));
            }
            if saved.seed != h.seed || saved.tick < h.start_tick || saved.tick > h.end_tick {
                return Err(error("saved checkpoint seed or tick differs"));
            }
        }
        if fault!(_options, DefaultSetup) {
            let _ = Sim::new::<G>(G::Args::default(), h.seed, identity).map_err(error)?;
        }
        let mut sim = match &capsule.starting_save {
            Some(bytes) => Sim::load::<G>(bytes).map_err(error)?,
            None => Sim::new::<G>(args, h.seed, identity).map_err(error)?,
        };
        if sim.tick() != h.start_tick {
            return Err(error("starting save tick differs"));
        }
        let checkpoints = BTreeMap::from([(sim.tick(), sim.checkpoint())]);
        let good = sim.checkpoint();
        for r in &capsule.records {
            let mut probe = good.open();
            for f in &r.frames {
                f.validate()?;
                for e in f.events() {
                    if !fault!(_options, AcceptArguments) {
                        probe.input(e.clone()).map_err(|e| {
                            error(format!("{} at tick {}: {e}", f.name(), r.tick.0))
                        })?;
                    }
                }
            }
        }

        Ok(Self {
            capsule: capsule.clone(),
            sim,
            checkpoints,
            load: Sim::load::<G>,
            ticks_stepped: 0,
            ticks_folded: 0,
            halted: None,
            good,
            #[cfg(test)]
            fault: crate::Fault::None,
        })
    }
    pub fn sim(&self) -> &Sim {
        &self.sim
    }
    pub fn deliver(
        &mut self,
        delivery: &mut Delivery,
        policy: Policy,
    ) -> Result<Vec<Outbound>, Error> {
        if let Some(e) = &self.halted {
            return Err(e.clone());
        }
        self.sim.deliver(delivery, policy).map_err(error)
    }
    fn bounds(&self, target: Tick) -> Result<(), Error> {
        if target < self.capsule.header.start_tick || target > self.capsule.end_tick() {
            return Err(error(format!(
                "tick {} is outside this capsule; choose a recorded boundary",
                target.0
            )));
        }
        Ok(())
    }
    pub fn step_to(&mut self, target: Tick) -> Result<(), Error> {
        if let Some(e) = &self.halted {
            return Err(e.clone());
        }
        if fault!(self, AllowPanic) {
            return self.step_inner(target);
        }
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.step_inner(target))) {
            Ok(result) => {
                if let Err(e) = &result {
                    if !fault!(self, ForgetFailure) {
                        self.halted = Some(e.clone());
                    }
                }
                result
            }
            Err(_) => {
                let e = error(format!("playback callback panicked at tick {}; seek to a validated checkpoint as a new history", self.sim.tick().0));
                if !fault!(self, KeepPoison) {
                    self.sim = self.good.open();
                }
                self.halted = Some(e.clone());
                Err(e)
            }
        }
    }
    fn step_inner(&mut self, target: Tick) -> Result<(), Error> {
        self.bounds(target)?;
        if target < self.sim.tick() {
            return Err(error("target is before playback; use seek"));
        }
        while self.sim.tick() < target {
            let r = self.capsule.record(self.sim.tick());
            for f in &r.frames {
                for e in f.events() {
                    self.sim.input(e.clone()).map_err(error)?;
                }
            }
            self.sim.step(1);
            self.ticks_stepped += 1;
            if r.hash.is_some_and(|h| h != self.sim.hash())
                || r.emitted.is_some_and(|h| h != self.sim.emitted_digest())
            {
                return Err(error(format!("replay hash or emitted digest differs at tick {}; use the recorded build and inputs", r.tick.0)));
            }
            if r.hash.is_some() {
                self.good = self.sim.checkpoint();
            }
            if r.hash.is_some()
                && (self.sim.tick().0 - self.capsule.header.start_tick.0)
                    .is_multiple_of(CHECKPOINT_INTERVAL)
            {
                self.checkpoints
                    .entry(self.sim.tick())
                    .or_insert_with(|| self.sim.checkpoint());
            }
        }
        Ok(())
    }
    /// Forward seek plays continuously. Backward seek starts a new history from
    /// the nearest retained or recorded checkpoint, retaining its pending output.
    pub fn seek(&mut self, target: Tick) -> Result<(), Error> {
        self.bounds(target)?;
        if self.halted.is_some() || target < self.sim.tick() {
            self.restore_nearest(target)?;
        }
        self.step_to(target)
    }
    fn restore_nearest(&mut self, target: Tick) -> Result<(), Error> {
        let kept = *self
            .checkpoints
            .range(..=target)
            .next_back()
            .expect("start checkpoint")
            .0;
        let saved = self.capsule.checkpoints.range(..=target).next_back();
        if let Some((tick, bytes)) = saved.filter(|(tick, _)| **tick > kept) {
            let mut loaded = (self.load)(bytes).map_err(error)?;
            let r = self.capsule.record(Tick(tick.0 - 1));
            if r.hash != Some(loaded.hash()) || r.emitted != Some(loaded.emitted_digest()) {
                return Err(error(
                    "checkpoint hash differs; seek to an earlier validated checkpoint",
                ));
            }
            self.checkpoints.insert(*tick, loaded.checkpoint());
            self.sim = loaded;
        } else {
            self.sim = self.checkpoints[&kept].open();
        }
        self.good = self.sim.checkpoint();
        self.halted = None;
        if fault!(self, DropPending) {
            let mut delivery = Delivery::new(self.sim.lifetime());
            self.sim
                .deliver(&mut delivery, Policy::Live)
                .map_err(error)?;
        }
        Ok(())
    }
    pub(crate) fn save_at(&mut self, target: Tick) -> Result<Vec<u8>, Error> {
        self.bounds(target)?;
        if fault!(self, SearchFromStart) {
            self.sim = self.checkpoints[&self.capsule.header.start_tick].open();
        } else {
            self.restore_nearest(target)?;
        }
        self.step_to(target)?;
        Ok(self.sim.save())
    }
    /// A new history with captured output; refuses takeover while playback is halted.
    pub fn take_over(mut self) -> Result<Sim, Error> {
        if let Some(e) = self.halted {
            return Err(e);
        }
        Ok(self.sim.checkpoint().open())
    }
}
