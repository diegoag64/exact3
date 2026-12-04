use crate::{cause, fault, refusal, Capsule, Error, Frame, Recorder};
use exact_game_core::{Checkpoint, Delivery, Outbound, Policy, Sim, Tick};
use exact_game_data::KeyMap;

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
    checkpoints: KeyMap<u64, Checkpoint>,
    frames: KeyMap<u64, Vec<Frame>>,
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
        let mut checkpoints = KeyMap::new();
        checkpoints.set(sim.tick().0, sim.checkpoint());
        Self {
            frontier: sim.tick(),
            sim,
            window,
            checkpoints,
            frames: KeyMap::new(),
            recorder: None,
            #[cfg(test)]
            fault: crate::Fault::None,
            #[cfg(test)]
            stale_output: Vec::new(),
        }
    }
    /// Records on confirmation, using the retained state immediately after each tick.
    /// Refuses a starting save whose capsule is over the byte limit (`Recorder::start`).
    pub fn recording(sim: Sim, window: u64, interval: u64) -> Result<Self, Error> {
        let recorder = Recorder::start(&sim, interval)?;
        let mut driver = Self::with_window(sim, window);
        driver.recorder = Some(recorder);
        Ok(driver)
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
    pub(crate) fn frames_at(&self, tick: Tick) -> &[Frame] {
        self.frames.get(tick.0).expect("retained frame")
    }
    #[cfg(test)]
    pub(crate) fn boundary_hash(&self, tick: Tick) -> u64 {
        self.checkpoints
            .get(tick.0)
            .expect("retained boundary")
            .open()
            .hash()
    }
    /// The simulated state. While paused behind the frontier, `tick()` names the
    /// stalled tick, not the tick the next `advance` call collects.
    pub fn sim(&self) -> &Sim {
        &self.sim
    }
    /// Retained checkpoint at boundary `tick` (state after `tick - 1`), if still in window.
    pub fn checkpoint(&self, tick: Tick) -> Option<&Checkpoint> {
        self.checkpoints.get(tick.0)
    }
    /// Retained input frames at `tick`, if any.
    pub fn retained_frames(&self, tick: Tick) -> Option<&[Frame]> {
        self.frames.get(tick.0).map(Vec::as_slice)
    }
    /// Next input frontier tick expected by `advance`.
    pub fn frontier(&self) -> Tick {
        self.frontier
    }
    /// Configured rollback window in ticks.
    pub fn window(&self) -> u64 {
        self.window
    }
    fn admit_slot(&self, adds: bool, advance: bool) -> Result<(), Error> {
        // Only a completed advance prunes the oldest slot before returning.
        if self.frames.len() as u64 + u64::from(adds) > self.window
            && (!advance || self.sim.tick() < self.frontier)
            && !fault!(self, UnboundedStall)
        {
            return Err(refusal::window_full());
        }
        Ok(())
    }
    fn merged(
        &self,
        tick: Tick,
        advance: bool,
        incoming: impl IntoIterator<Item = Frame>,
    ) -> Result<Vec<Frame>, Error> {
        let kept = self.frames.get(tick.0);
        if !fault!(self, LateAdmission) {
            self.admit_slot(kept.is_none(), advance)?;
        }
        let mut frames = kept.cloned().unwrap_or_default();
        for frame in incoming {
            frame.validate()?;
            if frame.tick() != tick {
                return Err(refusal::frontier_tick(tick.0));
            }
            if let Some(old) = frames.iter().find(|f| f.ordinal() == frame.ordinal()) {
                if (old.tag(), old.bytes()) != (frame.tag(), frame.bytes())
                    && !fault!(self, ReplaceConflict)
                {
                    return Err(refusal::frame_conflict(frame.name(), tick.0));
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
                sim.input(e.clone()).map_err(cause::call)?;
            }
        }
        Ok(())
    }
    fn validate(&self, tick: Tick, frames: &[Frame]) -> Result<(), Error> {
        let kept = (self.checkpoints.get(tick.0))
            .or_else(|| self.checkpoints.predecessor(tick.0).map(|(_, c)| c));
        let mut probe = kept.expect("retained boundary").open();
        Self::queue(&mut probe, frames)
    }
    fn step(&mut self, staged: &mut Vec<Checkpoint>) -> Result<(), Error> {
        let tick = self.sim.tick();
        // A stalled attempt queued this tick's frames; restart before queueing again.
        if self.sim.is_paused() {
            self.sim
                .restore(
                    staged
                        .last()
                        .filter(|c| c.tick() == tick)
                        .or_else(|| self.checkpoints.get(tick.0))
                        .expect("stalled checkpoint"),
                )
                .map_err(cause::call)?;
        }
        let mut frames = self.frames.get(tick.0).cloned().unwrap_or_default();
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
            self.sim.restore(&checkpoint).map_err(cause::call)?;
        }
        Self::queue(&mut self.sim, &frames)?;
        self.sim.step(1);
        if self.sim.tick() > tick {
            staged.push(self.sim.checkpoint());
        }
        Ok(())
    }
    fn catch_up(&mut self, staged: &mut Vec<Checkpoint>) -> Result<u64, Error> {
        let start = self.sim.tick();
        #[cfg(test)]
        let mut stalls = 0;
        while self.sim.tick() < self.frontier {
            let before = self.sim.tick();
            self.step(staged)?;
            if self.sim.tick() == before {
                #[cfg(test)]
                {
                    stalls += 1;
                    if stalls > 1 {
                        return Err(refusal::stalled(before.0, self.frontier.0));
                    }
                }
                if !fault!(self, SpinOnPause) {
                    break;
                }
            }
        }
        Ok(self.sim.tick().0 - start.0)
    }
    /// Keeps the old world and the one replaced frame until catch-up succeeds. New
    /// checkpoints are staged, so a refusal copies no retained history back.
    fn accept(&mut self, tick: Tick, frames: Vec<Frame>, advance: bool) -> Result<u64, Error> {
        let before = self.sim.checkpoint();
        let frontier = self.frontier;
        let previous = self.frames.insert(tick.0, frames);
        let rewind = tick < self.sim.tick() && !fault!(self, SkipRestore);
        let mut staged = Vec::new();
        let run = (|| {
            if advance {
                self.frontier = Tick(tick.0 + 1);
            }
            if rewind {
                self.sim
                    .restore(self.checkpoints.get(tick.0).expect("rollback checkpoint"))
                    .map_err(cause::call)?;
            }
            let ticks = self.catch_up(&mut staged)?;
            self.admit_slot(false, advance)?;
            Ok(ticks)
        })();
        if run.is_err() && !fault!(self, KeepRefusedCatchUp) {
            self.sim.restore(&before).map_err(cause::call)?;
            self.frontier = frontier;
            if !fault!(self, KeepRefusedFrame) {
                match previous {
                    Some(frames) => self.frames.set(tick.0, frames),
                    None => self.frames.erase(tick.0),
                }
            }
            return run;
        }
        if rewind {
            self.checkpoints.retain(|t, _| t <= tick.0);
        }
        for checkpoint in staged {
            self.checkpoints.set(checkpoint.tick().0, checkpoint);
        }
        run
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
            return Err(refusal::window_full());
        }
        let frames = self.merged(tick, true, frames)?;
        self.validate(tick, &frames)?;
        self.accept(tick, frames, true)?;
        if fault!(self, RecordSpeculative) {
            if let Some(r) = &mut self.recorder {
                let frames = self.frames.get(tick.0).expect("frontier frames").clone();
                let growth = r.grow((r.capsule.end_tick(), r.chain, r.len), frames, &self.sim)?;
                r.keep(growth);
            }
        }
        let oldest = Tick(self.sim.tick().0.saturating_sub(self.window));
        self.frames.retain(|t, _| t >= oldest.0);
        self.checkpoints.retain(|t, _| t >= oldest.0);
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
            return Err(refusal::confirmed(tick.0));
        }
        if tick > self.frontier {
            return Err(refusal::future(tick.0, now.0));
        }
        if tick.0
            < self
                .checkpoints
                .first_key_value()
                .expect("retained boundary")
                .0
        {
            if fault!(self, KeepExpired) {
                self.frames.set(tick.0, vec![frame]);
            }
            return Err(refusal::outside_window(tick.0, self.window, now.0));
        }
        let merged = self.merged(tick, false, [frame])?;
        if self
            .frames
            .get(tick.0)
            .is_some_and(|f| f.len() == merged.len())
        {
            return Ok(RollbackReport {
                paused_behind: self.paused_behind(),
                ..RollbackReport::default()
            });
        }
        self.validate(tick, &merged)?;
        #[cfg(test)]
        if tick < now && !fault!(self, SkipRestore) && fault!(self, KeepPending) {
            let mut abandoned = self.sim.checkpoint().open();
            let mut delivery = Delivery::new(abandoned.lifetime());
            self.stale_output.extend(
                abandoned
                    .deliver(&mut delivery, Policy::Live)
                    .map_err(cause::call)?,
            );
        }
        let resimulated_ticks = self.accept(tick, merged, false)?;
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
        self.confirm_content(through, false)
    }
    fn confirm_content(&mut self, through: Tick, seed: bool) -> Result<(), Error> {
        if through >= self.sim.tick() {
            return Err(refusal::unrun());
        }
        if let Some(r) = &self.recorder {
            if r.capsule.end_tick() <= through
                && !self.checkpoints.contains_key(r.capsule.end_tick().0)
            {
                return Err(refusal::released());
            }
        }
        if let Some(recorder) = self
            .recorder
            .as_ref()
            .filter(|r| r.capsule.end_tick() <= through)
        {
            crate::recorder::validate_content(
                self.frames
                    .iter()
                    .filter(|(tick, _)| {
                        *tick >= recorder.capsule.end_tick().0 && *tick <= through.0
                    })
                    .flat_map(|(_, frames)| frames)
                    .flat_map(Frame::events),
                seed,
            )?;
        }
        // Every tick the recording gains is measured against its byte limit before the
        // simulation confirms any.
        if fault!(self, ConfirmBeforeBudget) {
            self.sim.confirm(through).map_err(cause::call)?;
        }
        let mut growth = vec![];
        if let Some(recorder) = &mut self.recorder {
            let mut at = (recorder.capsule.end_tick(), recorder.chain, recorder.len);
            while at.0 <= through {
                let frames = self.frames.get(at.0 .0).cloned().unwrap_or_default();
                let checkpoint = self.checkpoints.get(at.0 .0 + 1);
                let state = checkpoint.expect("post-tick checkpoint").open();
                let grown = recorder.grow(at, frames, &state)?;
                recorder.admit(&grown)?;
                at = (grown.end, grown.chain, grown.len);
                growth.push(grown);
            }
        }
        if !fault!(self, ConfirmBeforeBudget) {
            self.sim.confirm(through).map_err(cause::call)?;
        }
        if let Some(recorder) = &mut self.recorder {
            growth.into_iter().for_each(|grown| recorder.keep(grown));
        }
        if !fault!(self, KeepLog) {
            self.sim.release_inputs(through);
        }
        self.frames.retain(|tick, _| tick > through.0);
        self.checkpoints.retain(|tick, _| tick > through.0);
        if !fault!(self, KeepLog) {
            self.checkpoints
                .for_each_mut(|_, checkpoint| checkpoint.release_inputs(through));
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
                .map_err(cause::call);
        }
        let out = self.sim.deliver(delivery, policy).map_err(cause::call)?;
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
    /// Finishes a recording when every completed tick is confirmed, or at its last tick
    /// where the next was refused for the capsule's byte limit.
    pub fn into_capsule(self) -> Result<Capsule, Error> {
        let r = self.recorder.ok_or_else(refusal::not_recording)?;
        if r.capsule.end_tick() != self.sim.tick() && r.full.is_none() {
            return Err(refusal::unconfirmed());
        }
        r.finish()
    }
}

#[cfg(test)]
mod content_recording {
    use super::*;
    use exact_game_core::*;
    #[derive(Clone, Copy, Data)]
    struct Blob(u64);
    components! { resources: [Blob] }
    struct Test;
    impl Game for Test {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
                .list(list())
                .supplied::<Blob>(|b, _| Ok(b))
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    fn acceptance(seed: bool) {
        let source = Content::default();
        let a = source.add(data::encode(&Blob(17)));
        let b = source.add(data::encode(&Blob(29)));
        let sim =
            Sim::new_with::<Test>((), 0, Identity::default(), &source, &[(Blob::ID, a)]).unwrap();
        let mut rollback = Rollback::recording(sim, 8, 1).unwrap();
        rollback.advance([]).unwrap();
        rollback
            .advance([Frame::Player {
                tick: Tick(1),
                ordinal: 0,
                player: Player(0),
                events: vec![InputEvent {
                    at: Tick(1),
                    player: Player(0),
                    kind: InputKind::Content {
                        resource: Blob::ID,
                        digest: b,
                    },
                }],
            }])
            .unwrap();
        let before = rollback.sim().save();
        let result = rollback.confirm_content(Tick(1), seed);
        assert!(result.is_err_and(|e| e.to_string() == "this build records no content edit; record with a build that has the capsule's content parts"), "rollback recorded a content edit");
        assert_eq!(rollback.sim().save(), before);
        assert_eq!(rollback.sim().confirmed_through(), None);
        let recorder = rollback.recorder.as_ref().unwrap();
        assert!(recorder.capsule.records.is_empty());
        assert_eq!(recorder.capsule.end_tick(), Tick(0));
        assert!(rollback.into_capsule().is_err());
    }
    #[test]
    fn content_refusal_precedes_confirmation_and_appends_nothing() {
        acceptance(false);
    }
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "rollback recorded a content edit")]
    fn seeded_rollback_recording_is_refused() {
        acceptance(true);
    }
}
