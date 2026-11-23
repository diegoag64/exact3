use crate::{capsule::error, fault, Capsule, Error, Frame, Recorder};
use exact_game_core::{Checkpoint, Delivery, Outbound, Policy, Sim, Tick};
use std::collections::BTreeMap;

/// Deltas of the simulation counters across the entire driver call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RollbackReport {
    pub resimulated_ticks: u64,
    /// The frontier still owed when pause prevents another simulation tick.
    pub paused_behind: Option<Tick>,
    pub pages_copied: u64,
    pub bytes_copied: u64,
}

/// The sole writer of a speculative simulation. At most window tick frames and
/// window + 1 boundary checkpoints survive; confirmation releases both prefixes.
/// `advance` moves the input frontier, even while a late pause stalls the simulation.
pub struct Rollback {
    sim: Sim,
    window: u64,
    frontier: Tick,
    checkpoints: BTreeMap<Tick, Checkpoint>,
    frames: BTreeMap<Tick, Vec<Frame>>,
    recorder: Option<Recorder>,
    #[cfg(test)]
    pub(crate) fault: crate::Fault,
    #[cfg(test)]
    stale_output: Vec<Outbound>,
}
impl Rollback {
    pub fn new(sim: Sim) -> Self {
        Self::with_window(sim, 8)
    }
    pub fn with_window(mut sim: Sim, window: u64) -> Self {
        assert!(window > 0, "use a nonzero rollback window");
        sim.hold_confirmation();
        let checkpoints = BTreeMap::from([(sim.tick(), sim.checkpoint())]);
        Self {
            frontier: sim.tick(),
            sim,
            window,
            checkpoints,
            frames: BTreeMap::new(),
            recorder: None,
            #[cfg(test)]
            fault: crate::Fault::None,
            #[cfg(test)]
            stale_output: Vec::new(),
        }
    }
    /// Records on confirmation, using the retained state immediately after each tick.
    pub fn recording(sim: Sim, window: u64, interval: u64) -> Self {
        let recorder = Recorder::start(&sim, interval);
        let mut driver = Self::with_window(sim, window);
        driver.recorder = Some(recorder);
        driver
    }
    // The simulation counts its retained input in development builds only.
    #[cfg(all(test, debug_assertions))]
    pub(crate) fn log_usage(&self) -> (usize, usize) {
        self.checkpoints
            .values()
            .map(Checkpoint::input_log_usage)
            .fold(self.sim.input_log_usage(), |a, b| (a.0 + b.0, a.1 + b.1))
    }
    #[cfg(test)]
    pub(crate) fn retained(&self) -> (usize, usize) {
        (self.checkpoints.len(), self.frames.len())
    }
    #[cfg(test)]
    pub(crate) fn boundary_hash(&self, tick: Tick) -> u64 {
        self.checkpoints[&tick].open().hash()
    }
    /// The simulated state. While paused behind the frontier, `tick()` names the
    /// stalled tick, not the tick the next `advance` call collects.
    pub fn sim(&self) -> &Sim {
        &self.sim
    }
    fn merged(
        &self,
        tick: Tick,
        incoming: impl IntoIterator<Item = Frame>,
    ) -> Result<Vec<Frame>, Error> {
        let mut frames = self.frames.get(&tick).cloned().unwrap_or_default();
        for frame in incoming {
            frame.validate()?;
            if frame.tick() != tick {
                return Err(error(format!(
                    "frontier frames must name the frontier tick {}; stamp the frame there",
                    tick.0
                )));
            }
            if let Some(old) = frames.iter().find(|f| f.ordinal() == frame.ordinal()) {
                if (old.tag(), old.bytes()) != (frame.tag(), frame.bytes())
                    && !fault!(self, ReplaceConflict)
                {
                    return Err(error(format!(
                        "conflicting {} frame at tick {}; resend the original frame",
                        frame.name(),
                        tick.0
                    )));
                }
                if fault!(self, ForgetDuplicate) {
                    frames.push(frame);
                }
            } else {
                frames.push(frame);
            }
        }
        frames.sort_by_key(Frame::ordinal);
        Ok(frames)
    }
    fn queue(sim: &mut Sim, frames: &[Frame]) -> Result<(), Error> {
        for f in frames {
            for e in f.events() {
                sim.input(e.clone()).map_err(error)?;
            }
        }
        Ok(())
    }
    fn validate(&self, tick: Tick, frames: &[Frame]) -> Result<(), Error> {
        let mut probe = self
            .checkpoints
            .range(..=tick)
            .next_back()
            .expect("retained boundary")
            .1
            .open();
        Self::queue(&mut probe, frames)
    }
    fn step(&mut self) -> Result<(), Error> {
        let tick = self.sim.tick();
        // A stalled attempt queued this tick's frames; restart before queueing again.
        if self.sim.is_paused() {
            self.sim.restore(&self.checkpoints[&tick]).map_err(error)?;
        }
        let mut frames = self.frames.get(&tick).cloned().unwrap_or_default();
        if fault!(self, SortEvents) {
            for f in &mut frames {
                if let Frame::Player { events, .. } = f {
                    events.sort_by_key(exact_game_data::encode);
                    events.dedup();
                }
            }
        }
        if fault!(self, CopyAgain) {
            let checkpoint = self.sim.checkpoint();
            Self::queue(&mut self.sim, &frames)?;
            self.sim.step(1);
            self.sim.restore(&checkpoint).map_err(error)?;
        }
        Self::queue(&mut self.sim, &frames)?;
        self.sim.step(1);
        if self.sim.tick() > tick {
            self.checkpoints
                .insert(self.sim.tick(), self.sim.checkpoint());
        }
        Ok(())
    }
    fn catch_up(&mut self) -> Result<u64, Error> {
        let start = self.sim.tick();
        #[cfg(test)]
        let mut stalls = 0;
        while self.sim.tick() < self.frontier {
            let before = self.sim.tick();
            self.step()?;
            if self.sim.tick() == before {
                #[cfg(test)]
                {
                    stalls += 1;
                    if stalls > 1 {
                        return Err(error("resimulation stalled"));
                    }
                }
                if !fault!(self, SpinOnPause) {
                    break;
                }
            }
        }
        Ok(self.sim.tick().0 - start.0)
    }
    fn paused_behind(&self) -> Option<Tick> {
        (self.sim.tick() < self.frontier).then_some(self.frontier)
    }
    /// Collects frames at the frontier and advances it by one, then catches up as
    /// far as pause permits. Frames naming another tick are refused; callers keep
    /// the frontier independently of `sim().tick()` while paused behind.
    pub fn advance(
        &mut self,
        frames: impl IntoIterator<Item = Frame>,
    ) -> Result<RollbackReport, Error> {
        let before = self.sim.counters();
        let tick = if fault!(self, StampStalledTick) {
            self.sim.tick()
        } else {
            self.frontier
        };
        if self
            .recorder
            .as_ref()
            .is_some_and(|r| tick.0 - r.capsule.end_tick().0 >= self.window)
        {
            return Err(error(
                "recording window is full; confirm retained ticks before advancing",
            ));
        }
        let frames = self.merged(tick, frames)?;
        self.validate(tick, &frames)?;
        self.frames.insert(tick, frames);
        self.frontier = Tick(tick.0 + 1);
        self.catch_up()?;
        if fault!(self, RecordSpeculative) {
            if let Some(r) = &mut self.recorder {
                r.append(self.frames[&tick].clone(), &self.sim)?;
            }
        }
        let oldest = Tick(self.sim.tick().0.saturating_sub(self.window));
        self.frames.retain(|t, _| *t >= oldest);
        self.checkpoints.retain(|t, _| *t >= oldest);
        let after = self.sim.counters();
        Ok(RollbackReport {
            resimulated_ticks: 0,
            paused_behind: self.paused_behind(),
            pages_copied: after.pages_copied() - before.pages_copied(),
            bytes_copied: after.bytes_copied() - before.bytes_copied(),
        })
    }
    /// Duplicates within the unconfirmed window change nothing. Confirmed ticks,
    /// released checkpoints, future ticks and conflicting frames are refused.
    pub fn receive(&mut self, frame: Frame) -> Result<RollbackReport, Error> {
        let before = self.sim.counters();
        let (tick, now) = (frame.tick(), self.sim.tick());
        if self.sim.confirmed_through().is_some_and(|t| tick <= t) && !fault!(self, AcceptConfirmed)
        {
            return Err(error(format!(
                "tick {} is confirmed; send an unconfirmed frame",
                tick.0
            )));
        }
        if tick > self.frontier {
            return Err(error(format!(
                "tick {} is in the future at {}; send a past or present frame",
                tick.0, now.0
            )));
        }
        if tick < *self.checkpoints.keys().next().expect("retained boundary") {
            if fault!(self, KeepExpired) {
                self.frames.insert(tick, vec![frame]);
            }
            return Err(error(format!(
                "tick {} is outside the {}-tick window at {}; increase the window",
                tick.0, self.window, now.0
            )));
        }
        let merged = self.merged(tick, [frame])?;
        if self
            .frames
            .get(&tick)
            .is_some_and(|f| f.len() == merged.len())
        {
            return Ok(RollbackReport {
                paused_behind: self.paused_behind(),
                ..RollbackReport::default()
            });
        }
        self.validate(tick, &merged)?;
        self.frames.insert(tick, merged);
        if tick < now && !fault!(self, SkipRestore) {
            #[cfg(test)]
            if fault!(self, KeepPending) {
                let mut abandoned = self.sim.checkpoint().open();
                let mut delivery = Delivery::new(abandoned.lifetime());
                self.stale_output.extend(
                    abandoned
                        .deliver(&mut delivery, Policy::Live)
                        .map_err(error)?,
                );
            }
            self.sim.restore(&self.checkpoints[&tick]).map_err(error)?;
            self.checkpoints.retain(|t, _| *t <= tick);
        }
        let resimulated_ticks = self.catch_up()?;
        if fault!(self, ForgetFrontier) {
            self.frontier = self.sim.tick();
        }
        let after = self.sim.counters();
        Ok(RollbackReport {
            resimulated_ticks,
            paused_behind: self.paused_behind(),
            pages_copied: after.pages_copied() - before.pages_copied(),
            bytes_copied: after.bytes_copied() - before.bytes_copied(),
        })
    }
    pub fn confirm(&mut self, through: Tick) -> Result<(), Error> {
        if through >= self.sim.tick() {
            return Err(error("cannot confirm an unrun tick; advance first"));
        }
        if let Some(r) = &self.recorder {
            if r.capsule.end_tick() <= through
                && !self.checkpoints.contains_key(&r.capsule.end_tick())
            {
                return Err(error(
                    "recording checkpoint was released; confirm within the window",
                ));
            }
        }
        self.sim.confirm(through).map_err(error)?;
        if let Some(recorder) = &mut self.recorder {
            while recorder.capsule.end_tick() <= through {
                let tick = recorder.capsule.end_tick();
                recorder.append(
                    self.frames.get(&tick).cloned().unwrap_or_default(),
                    &self.checkpoints[&Tick(tick.0 + 1)].open(),
                )?;
            }
        }
        if !fault!(self, KeepLog) {
            self.sim.release_inputs(through);
        }
        self.frames.retain(|tick, _| *tick > through);
        self.checkpoints.retain(|tick, _| *tick > through);
        if !fault!(self, KeepLog) {
            for checkpoint in self.checkpoints.values_mut() {
                checkpoint.release_inputs(through);
            }
        }
        Ok(())
    }
    pub fn deliver(
        &mut self,
        delivery: &mut Delivery,
        policy: Policy,
    ) -> Result<Vec<Outbound>, Error> {
        if fault!(self, Redeliver) {
            return self
                .sim
                .deliver(&mut Delivery::new(self.sim.lifetime()), policy)
                .map_err(error);
        }
        let out = self.sim.deliver(delivery, policy).map_err(error)?;
        #[cfg(test)]
        let out = {
            let mut out = out;
            if fault!(self, KeepPending) {
                out.append(&mut self.stale_output);
            }
            out
        };
        Ok(out)
    }
    /// Finishes a recording only when every completed tick is confirmed.
    pub fn into_capsule(self) -> Result<Capsule, Error> {
        let r = self
            .recorder
            .ok_or_else(|| error("start with Rollback::recording"))?;
        if r.capsule.end_tick() != self.sim.tick() {
            return Err(error("confirm all ticks before finishing the capsule"));
        }
        Ok(r.finish())
    }
}
