use crate::types::{
    AdvanceOutcome, AudioProbe, Cmp, FactValue, FactsDelta, FrameCapture, LookFilter, LookProvider,
    LookSnapshot, Observation, ObserveMask, PlaytestAdapter, PlaytestError, RecordedDrive,
    RecordedInput, RecordedPin, StopOn, StopReason, DEFAULT_MAX_STEP_BUDGET, MAX_CHECKPOINTS,
    MAX_EVENTS_RETAINED,
};
use exact_game_core::{
    data, Checkpoint, Delivery, Game, Identity, Inbound, InputEvent, InputKind, Owner, Player,
    Pointer, PointerPhase, Policy, Settings, Sim, Tick, ViewId,
};
use exact_game_data::{shared_sort_by, OrderedMap, OrderedSet};
use std::marker::PhantomData;

struct CheckpointSlot<A> {
    checkpoint: Checkpoint,
    adapter: A,
    settings: Settings,
    input_log_len: usize,
    total_ticks_run: u64,
}

/// Interactive frozen-by-default agent playtest session (LLP 1183.027).
pub struct PlaytestSession<G: Game, A: PlaytestAdapter<G>> {
    sim: Sim,
    args_bytes: Vec<u8>,
    seed: u64,
    identity: Identity,
    delivery: Delivery,
    settings: Settings,
    adapter: A,
    max_step_budget: u64,
    max_checkpoints: usize,
    input_log: Vec<RecordedInput>,
    total_ticks_run: u64,
    events_ring: Vec<(Tick, String)>,
    dropped_events: u64,
    last_observed_facts: Option<(Tick, OrderedMap<String, FactValue>)>,
    checkpoints: OrderedMap<String, CheckpointSlot<A>>,
    look_provider: Option<Box<dyn LookProvider>>,
    audio_probe: Option<Box<dyn AudioProbe>>,
    frame_capture: Option<Box<dyn FrameCapture>>,
    looks_need_reset: bool,
    looks_dirty: bool,
    #[cfg(debug_assertions)]
    seed_skip_log_truncate: bool,
    _game: PhantomData<G>,
}

impl<G: Game, A: PlaytestAdapter<G>> PlaytestSession<G, A> {
    /// Creates a new frozen playtest session starting at `Tick(0)`.
    pub fn new(
        args: G::Args,
        seed: u64,
        identity: Identity,
        adapter: A,
    ) -> Result<Self, PlaytestError> {
        let args_bytes = data::encode(&args);
        let sim = Sim::new::<G>(args, seed, identity)
            .map_err(|e| PlaytestError::InitFailed(format!("{e:?}")))?;
        let delivery = Delivery::new(sim.lifetime());
        Ok(Self {
            sim,
            args_bytes,
            seed,
            identity,
            delivery,
            settings: Settings::default(),
            adapter,
            max_step_budget: DEFAULT_MAX_STEP_BUDGET,
            max_checkpoints: MAX_CHECKPOINTS,
            input_log: Vec::new(),
            total_ticks_run: 0,
            events_ring: Vec::new(),
            dropped_events: 0,
            last_observed_facts: None,
            checkpoints: OrderedMap::new(),
            look_provider: None,
            audio_probe: None,
            frame_capture: None,
            looks_need_reset: true,
            looks_dirty: true,
            #[cfg(debug_assertions)]
            seed_skip_log_truncate: false,
            _game: PhantomData,
        })
    }

    pub fn with_look_provider(mut self, provider: Box<dyn LookProvider>) -> Self {
        self.look_provider = Some(provider);
        self.looks_need_reset = true;
        self.looks_dirty = true;
        self
    }

    pub fn with_audio_probe(mut self, probe: Box<dyn AudioProbe>) -> Self {
        self.audio_probe = Some(probe);
        self
    }

    pub fn with_frame_capture(mut self, capture: Box<dyn FrameCapture>) -> Self {
        self.frame_capture = Some(capture);
        self
    }

    pub fn set_max_step_budget(&mut self, limit: u64) -> Result<(), PlaytestError> {
        if limit == 0 {
            return Err(PlaytestError::BudgetExceeded {
                requested: 0,
                limit: 1,
            });
        }
        self.max_step_budget = limit;
        Ok(())
    }

    pub fn set_max_checkpoints(&mut self, limit: usize) -> Result<(), PlaytestError> {
        if limit == 0 {
            return Err(PlaytestError::CheckpointLimitReached { limit: 0 });
        }
        self.max_checkpoints = limit;
        Ok(())
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_skip_log_truncate(&mut self) {
        self.seed_skip_log_truncate = true;
    }

    pub fn sim(&self) -> &Sim {
        &self.sim
    }

    pub fn tick(&self) -> Tick {
        self.sim.tick()
    }

    pub fn world_hash(&self) -> u64 {
        self.sim.hash()
    }

    pub fn is_paused(&self) -> bool {
        self.sim.is_paused()
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
        self.looks_dirty = true;
    }

    pub fn max_step_budget(&self) -> u64 {
        self.max_step_budget
    }

    /// Advances exactly `ticks` ticks (stopping early with [`StopReason::Paused`] if paused).
    pub fn step(&mut self, ticks: u64) -> Result<AdvanceOutcome, PlaytestError> {
        if ticks == 0 || ticks > self.max_step_budget {
            return Err(PlaytestError::BudgetExceeded {
                requested: ticks,
                limit: self.max_step_budget,
            });
        }
        let start_tick = self.sim.tick();
        for _ in 0..ticks {
            if self.sim.is_paused() {
                let end_tick = self.sim.tick();
                return Ok(AdvanceOutcome {
                    start_tick,
                    end_tick,
                    ticks_run: end_tick.0.saturating_sub(start_tick.0),
                    stopped_by: StopReason::Paused,
                    world_hash: self.sim.hash(),
                });
            }
            let _ = self.step_one_tick();
        }
        let end_tick = self.sim.tick();
        Ok(AdvanceOutcome {
            start_tick,
            end_tick,
            ticks_run: end_tick.0.saturating_sub(start_tick.0),
            stopped_by: StopReason::CompletedSteps,
            world_hash: self.sim.hash(),
        })
    }

    /// Advances tick-by-tick up to `max_ticks` until `stop` triggers (or world pauses).
    pub fn run_until(
        &mut self,
        stop: &StopOn,
        max_ticks: u64,
    ) -> Result<AdvanceOutcome, PlaytestError> {
        if max_ticks == 0 || max_ticks > self.max_step_budget {
            return Err(PlaytestError::BudgetExceeded {
                requested: max_ticks,
                limit: self.max_step_budget,
            });
        }
        stop.validate(self.max_step_budget)?;
        let start_tick = self.sim.tick();
        let needs_facts = stop.needs_facts();
        let baseline = if needs_facts {
            let mut m = OrderedMap::new();
            self.adapter.observe_facts(&self.sim.world(), &mut m);
            Some(m)
        } else {
            None
        };

        // Level predicates (`PausedIs`, typed `FactThreshold`) are checked before stepping.
        if let Some(reason) = eval_level_stop(stop, self.sim.is_paused(), baseline.as_ref()) {
            return Ok(AdvanceOutcome {
                start_tick,
                end_tick: start_tick,
                ticks_run: 0,
                stopped_by: reason,
                world_hash: self.sim.hash(),
            });
        }

        let mut facts_now = OrderedMap::new();
        for stepped in 1..=max_ticks {
            if self.sim.is_paused() {
                let end_tick = self.sim.tick();
                return Ok(AdvanceOutcome {
                    start_tick,
                    end_tick,
                    ticks_run: end_tick.0.saturating_sub(start_tick.0),
                    stopped_by: StopReason::Paused,
                    world_hash: self.sim.hash(),
                });
            }
            let tick_events = self.step_one_tick();
            let now_tick = self.sim.tick();
            if needs_facts {
                facts_now = OrderedMap::new();
                self.adapter
                    .observe_facts(&self.sim.world(), &mut facts_now);
            }
            // Evaluate post-tick StopOn BEFORE looping to next tick's paused guard so
            // `StopOn::PausedIs(true)` wins on the tick the world transitions to paused.
            if let Some(reason) = eval_post_tick_stop(
                stop,
                stepped,
                now_tick,
                self.sim.is_paused(),
                &tick_events,
                baseline.as_ref(),
                if needs_facts { Some(&facts_now) } else { None },
            ) {
                return Ok(AdvanceOutcome {
                    start_tick,
                    end_tick: now_tick,
                    ticks_run: now_tick.0.saturating_sub(start_tick.0),
                    stopped_by: reason,
                    world_hash: self.sim.hash(),
                });
            }
        }
        let end_tick = self.sim.tick();
        Ok(AdvanceOutcome {
            start_tick,
            end_tick,
            ticks_run: end_tick.0.saturating_sub(start_tick.0),
            stopped_by: StopReason::BudgetReached { max_ticks },
            world_hash: self.sim.hash(),
        })
    }

    fn step_one_tick(&mut self) -> Vec<String> {
        self.sim.step(1);
        self.total_ticks_run = self.total_ticks_run.saturating_add(1);
        self.looks_dirty = true;
        let now_tick = self.sim.tick();
        let outbound = self
            .sim
            .deliver(&mut self.delivery, Policy::Live)
            .unwrap_or_default();
        let mut tick_events = Vec::new();
        self.adapter
            .tick_events(&self.sim.world(), now_tick, &outbound, &mut tick_events);
        for ev in &tick_events {
            if self.events_ring.len() >= MAX_EVENTS_RETAINED {
                self.events_ring.remove(0);
                self.dropped_events = self.dropped_events.saturating_add(1);
            }
            self.events_ring.push((now_tick, ev.clone()));
        }
        tick_events
    }

    fn admit_event(&mut self, event: InputEvent) -> Result<(), PlaytestError> {
        let enqueue = self.sim.tick();
        self.sim
            .input(event.clone())
            .map_err(|e| PlaytestError::InputRefused(format!("{e:?}")))?;
        self.input_log.push(RecordedInput { enqueue, event });
        Ok(())
    }

    pub fn press(
        &mut self,
        player: Player,
        action: impl Into<String>,
    ) -> Result<(), PlaytestError> {
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player,
            kind: InputKind::Pressed(action.into()),
        })
    }

    pub fn release(
        &mut self,
        player: Player,
        action: impl Into<String>,
    ) -> Result<(), PlaytestError> {
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player,
            kind: InputKind::Released(action.into()),
        })
    }

    /// Releases every action currently held by `player` (from authoritative `Sim::holding()`)
    /// in canonical sorted order.
    pub fn release_all(&mut self, player: Player) -> Result<usize, PlaytestError> {
        let mut held = OrderedSet::new();
        for ev in self.sim.holding() {
            if ev.player == player {
                if let InputKind::Pressed(name) = ev.kind {
                    held.insert(name);
                }
            }
        }
        let actions: Vec<String> = held.iter().cloned().collect();
        for name in &actions {
            self.release(player, name.clone())?;
        }
        Ok(actions.len())
    }

    /// Queues `Pressed` at current tick and `Released` at `now + hold_ticks` (both with
    /// `enqueue: now`) so `Sim::hash()` and exported `Drive` stay identical mid-tap.
    pub fn tap(
        &mut self,
        player: Player,
        action: impl Into<String>,
        hold_ticks: u64,
    ) -> Result<(), PlaytestError> {
        if hold_ticks == 0 || hold_ticks > self.max_step_budget {
            return Err(PlaytestError::BudgetExceeded {
                requested: hold_ticks,
                limit: self.max_step_budget,
            });
        }
        let name = action.into();
        let now = self.sim.tick();
        self.admit_event(InputEvent {
            at: now,
            player,
            kind: InputKind::Pressed(name.clone()),
        })?;
        self.admit_event(InputEvent {
            at: Tick(now.0.saturating_add(hold_ticks)),
            player,
            kind: InputKind::Released(name),
        })
    }

    pub fn axis(
        &mut self,
        player: Player,
        name: impl Into<String>,
        value: [f32; 2],
    ) -> Result<(), PlaytestError> {
        if !value[0].is_finite() || !value[1].is_finite() {
            return Err(PlaytestError::NonFiniteInput("axis"));
        }
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player,
            kind: InputKind::Axis(name.into(), value),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pointer(
        &mut self,
        player: Player,
        view: ViewId,
        phase: PointerPhase,
        x_px: f32,
        y_px: f32,
        view_size_px: [u32; 2],
        scale: f32,
    ) -> Result<(), PlaytestError> {
        let ptr = make_pointer(view, phase, x_px, y_px, view_size_px, scale)?;
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player,
            kind: InputKind::Pointer(ptr),
        })
    }

    /// Clicks the visible screen pixel of `target` from the attached [`LookProvider`],
    /// refusing absent, offscreen, zero-extent, or `IdBuffer`-occluded owners.
    pub fn click_owner(
        &mut self,
        player: Player,
        target: &Owner,
        view: ViewId,
        hold_ticks: u64,
    ) -> Result<[f32; 2], PlaytestError> {
        if hold_ticks == 0 || hold_ticks > self.max_step_budget {
            return Err(PlaytestError::BudgetExceeded {
                requested: hold_ticks,
                limit: self.max_step_budget,
            });
        }
        let snap = self.snapshot_looks(view)?;
        let matches: Vec<_> = snap.seen.iter().filter(|s| &s.owner == target).collect();
        if matches.is_empty() {
            return Err(PlaytestError::OwnerNotVisible(format!("{target:?}")));
        }
        // If any entry reports IdBuffer coverage, prefer one with visible pixels and refuse if all are occluded.
        if matches.iter().any(|m| m.visible_pixels.is_some()) {
            if let Some(vis) = matches.iter().find(|m| m.visible_pixels.unwrap_or(0) > 0) {
                let pt = vis
                    .visible_point_px
                    .or_else(|| clipped_center(vis.rect_px, snap.view_size_px))
                    .ok_or_else(|| PlaytestError::OwnerNotVisible(format!("{target:?}")))?;
                self.enqueue_click(
                    player,
                    view,
                    pt,
                    snap.view_size_px,
                    snap.view_scale,
                    hold_ticks,
                )?;
                return Ok(pt);
            }
            let mut occluders = Vec::new();
            for m in &matches {
                occluders.extend(m.occluded_by.iter().cloned());
            }
            return Err(PlaytestError::OwnerOccluded { occluders });
        }
        let mut union = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for m in &matches {
            union[0] = union[0].min(m.rect_px[0]);
            union[1] = union[1].min(m.rect_px[1]);
            union[2] = union[2].max(m.rect_px[2]);
            union[3] = union[3].max(m.rect_px[3]);
        }
        let pt = clipped_center(union, snap.view_size_px)
            .ok_or_else(|| PlaytestError::OwnerNotVisible(format!("{target:?} clipped empty")))?;
        self.enqueue_click(
            player,
            view,
            pt,
            snap.view_size_px,
            snap.view_scale,
            hold_ticks,
        )?;
        Ok(pt)
    }

    fn enqueue_click(
        &mut self,
        player: Player,
        view: ViewId,
        pt: [f32; 2],
        view_size_px: [u32; 2],
        scale: f32,
        hold_ticks: u64,
    ) -> Result<(), PlaytestError> {
        let down = make_pointer(view, PointerPhase::Down, pt[0], pt[1], view_size_px, scale)?;
        let up = make_pointer(view, PointerPhase::Up, pt[0], pt[1], view_size_px, scale)?;
        let now = self.sim.tick();
        self.admit_event(InputEvent {
            at: now,
            player,
            kind: InputKind::Pointer(down),
        })?;
        self.admit_event(InputEvent {
            at: Tick(now.0.saturating_add(hold_ticks)),
            player,
            kind: InputKind::Pointer(up),
        })
    }

    /// Enqueues a deterministic linear pointer drag across `steps` ticks (`Down`, `Move`s, `Up`).
    #[allow(clippy::too_many_arguments)]
    pub fn drag(
        &mut self,
        player: Player,
        view: ViewId,
        from_px: [f32; 2],
        to_px: [f32; 2],
        steps: u64,
        view_size_px: [u32; 2],
        scale: f32,
    ) -> Result<(), PlaytestError> {
        if steps == 0 || steps > self.max_step_budget {
            return Err(PlaytestError::BudgetExceeded {
                requested: steps,
                limit: self.max_step_budget,
            });
        }
        let down = make_pointer(
            view,
            PointerPhase::Down,
            from_px[0],
            from_px[1],
            view_size_px,
            scale,
        )?;
        let up = make_pointer(
            view,
            PointerPhase::Up,
            to_px[0],
            to_px[1],
            view_size_px,
            scale,
        )?;
        let now = self.sim.tick();
        self.admit_event(InputEvent {
            at: now,
            player,
            kind: InputKind::Pointer(down),
        })?;
        for i in 1..steps {
            let t = (i as f64) / (steps as f64);
            let x =
                (f64::from(from_px[0]) + (f64::from(to_px[0]) - f64::from(from_px[0])) * t) as f32;
            let y =
                (f64::from(from_px[1]) + (f64::from(to_px[1]) - f64::from(from_px[1])) * t) as f32;
            let mv = make_pointer(view, PointerPhase::Move, x, y, view_size_px, scale)?;
            self.admit_event(InputEvent {
                at: Tick(now.0.saturating_add(i)),
                player,
                kind: InputKind::Pointer(mv),
            })?;
        }
        self.admit_event(InputEvent {
            at: Tick(now.0.saturating_add(steps)),
            player,
            kind: InputKind::Pointer(up),
        })
    }

    pub fn message(
        &mut self,
        player: Player,
        topic: impl Into<String>,
        payload: Vec<u8>,
    ) -> Result<(), PlaytestError> {
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player,
            kind: InputKind::Message(Inbound {
                topic: topic.into(),
                payload,
            }),
        })
    }

    /// Updates the game's `Args` deterministically (including its declared `pause` field).
    pub fn set_args(&mut self, args: &G::Args) -> Result<(), PlaytestError> {
        let at = self.sim.tick();
        self.admit_event(InputEvent {
            at,
            player: Player(0),
            kind: InputKind::Arguments(data::encode(args)),
        })
    }

    /// Captures an O(1) CoW [`Checkpoint`] alongside adapter, settings, and input-log prefix.
    pub fn save_checkpoint(&mut self, name: impl Into<String>) -> Result<Tick, PlaytestError> {
        let name = name.into();
        if self.checkpoints.get(&name).is_none() && self.checkpoints.len() >= self.max_checkpoints {
            return Err(PlaytestError::CheckpointLimitReached {
                limit: self.max_checkpoints,
            });
        }
        let tick = self.sim.tick();
        let slot = CheckpointSlot {
            checkpoint: self.sim.checkpoint(),
            adapter: self.adapter.clone(),
            settings: self.settings,
            input_log_len: self.input_log.len(),
            total_ticks_run: self.total_ticks_run,
        };
        self.checkpoints.insert(name, slot);
        Ok(tick)
    }

    /// Restores a saved O(1) CoW checkpoint (reusable across multiple branches).
    pub fn restore_checkpoint(&mut self, name: &str) -> Result<Tick, PlaytestError> {
        let Some(slot) = self.checkpoints.get(&name.to_string()) else {
            return Err(PlaytestError::UnknownCheckpoint(name.to_string()));
        };
        self.sim = slot.checkpoint.open();
        self.delivery = Delivery::new(self.sim.lifetime());
        #[cfg(debug_assertions)]
        let skip_trunc = self.seed_skip_log_truncate;
        #[cfg(not(debug_assertions))]
        let skip_trunc = false;
        if !skip_trunc {
            self.input_log.truncate(slot.input_log_len);
        }
        self.adapter = slot.adapter.clone();
        self.settings = slot.settings;
        self.total_ticks_run = slot.total_ticks_run;
        self.events_ring.clear();
        self.dropped_events = 0;
        self.last_observed_facts = None;
        self.looks_need_reset = true;
        self.looks_dirty = true;
        Ok(self.sim.tick())
    }

    /// Returns a fresh O(1) CoW [`Checkpoint`] directly usable with `shrink_schedule`.
    pub fn export_checkpoint(&mut self) -> Checkpoint {
        self.sim.checkpoint()
    }

    /// Exports canonical bytes wire-compatible with `exact_game_scenario::drive::<G>(&bytes)`.
    pub fn export_drive_bytes(&self) -> Result<Vec<u8>, PlaytestError> {
        if self.sim.is_paused() {
            return Err(PlaytestError::PausedWorldCannotExportDrive {
                tick: self.sim.tick(),
            });
        }
        let drive = RecordedDrive {
            arguments: self.args_bytes.clone(),
            seed: self.seed,
            identity: self.identity,
            inputs: self.input_log.clone(),
            pins: vec![RecordedPin {
                tick: self.sim.tick(),
                input_cursor: self.input_log.len() as u64,
            }],
        };
        Ok(data::encode(&drive))
    }

    fn snapshot_looks(&mut self, view: ViewId) -> Result<LookSnapshot, PlaytestError> {
        let Some(provider) = self.look_provider.as_mut() else {
            return Err(PlaytestError::NoLookProvider);
        };
        if self.looks_need_reset {
            provider.on_reset(&mut self.sim, &self.settings);
            self.looks_need_reset = false;
            self.looks_dirty = false;
        } else if self.looks_dirty {
            provider.on_sync(&mut self.sim, &self.settings);
            self.looks_dirty = false;
        }
        provider
            .snapshot(&self.sim, view)
            .ok_or_else(|| PlaytestError::OwnerNotVisible(format!("view {} unavailable", view.0)))
    }

    /// Materializes only the channels requested in `mask`.
    pub fn observe(&mut self, mask: ObserveMask, filter: &LookFilter, view: ViewId) -> Observation {
        let tick = self.sim.tick();
        let mut held_actions = Vec::new();
        for ev in self.sim.holding() {
            if let InputKind::Pressed(action) = ev.kind {
                let entry = (ev.player.0, action);
                if !held_actions.contains(&entry) {
                    held_actions.push(entry);
                }
            }
        }
        shared_sort_by(&mut held_actions, |a, b| a.cmp(b));
        let checkpoints: Vec<String> = self.checkpoints.iter().map(|(k, _)| k.clone()).collect();

        let need_facts =
            mask.contains(ObserveMask::FACTS) || mask.contains(ObserveMask::FACTS_DELTA);
        let mut facts_map = OrderedMap::new();
        if need_facts {
            self.adapter
                .observe_facts(&self.sim.world(), &mut facts_map);
        }
        let facts = if mask.contains(ObserveMask::FACTS) {
            Some(
                facts_map
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            )
        } else {
            None
        };
        let facts_delta = if mask.contains(ObserveMask::FACTS_DELTA) {
            let delta = compute_facts_delta(self.last_observed_facts.as_ref(), &facts_map);
            self.last_observed_facts = Some((tick, facts_map));
            Some(delta)
        } else {
            None
        };

        let (events, dropped_events) = if mask.contains(ObserveMask::EVENTS) {
            let evs = std::mem::take(&mut self.events_ring);
            let dropped = self.dropped_events;
            self.dropped_events = 0;
            (Some(evs), dropped)
        } else {
            (None, self.dropped_events)
        };

        let looks = if mask.contains(ObserveMask::LOOKS) {
            self.snapshot_looks(view).ok().map(|mut snap| {
                if let Some(ref want) = filter.owner {
                    snap.seen.retain(|s| &s.owner == want);
                }
                if filter.overlay_only {
                    snap.seen.retain(|s| s.overlay);
                }
                if let Some(max) = filter.max_entries {
                    snap.seen.truncate(max);
                }
                snap
            })
        } else {
            None
        };

        let audio = if mask.contains(ObserveMask::AUDIO) {
            self.audio_probe.as_mut().and_then(|p| p.drain_summary())
        } else {
            None
        };

        let screenshot_png = if mask.contains(ObserveMask::SCREENSHOT) {
            self.frame_capture
                .as_mut()
                .and_then(|c| c.capture_png(&self.sim, view).ok())
        } else {
            None
        };

        Observation {
            tick,
            paused: self.sim.is_paused(),
            world_hash: self.sim.hash(),
            total_ticks_run: self.total_ticks_run,
            held_actions,
            checkpoints,
            facts,
            facts_delta,
            events,
            dropped_events,
            looks,
            audio,
            screenshot_png,
        }
    }
}

fn make_pointer(
    view: ViewId,
    phase: PointerPhase,
    x_px: f32,
    y_px: f32,
    view_size_px: [u32; 2],
    scale: f32,
) -> Result<Pointer, PlaytestError> {
    if !x_px.is_finite() || !y_px.is_finite() {
        return Err(PlaytestError::NonFiniteInput("pointer"));
    }
    if !scale.is_finite() || scale <= 0.0 {
        return Err(PlaytestError::InvalidScale(format!(
            "scale {scale} must be finite and > 0"
        )));
    }
    let scale64 = f64::from(scale);
    let sx = (f64::from(x_px) / scale64 * 64.0).round();
    let sy = (f64::from(y_px) / scale64 * 64.0).round();
    if sx < f64::from(i32::MIN)
        || sx > f64::from(i32::MAX)
        || sy < f64::from(i32::MIN)
        || sy > f64::from(i32::MAX)
    {
        return Err(PlaytestError::InvalidCoordinate(format!(
            "pointer ({x_px}, {y_px}) exceeds i32 1/64-pt range"
        )));
    }
    let vw = (f64::from(view_size_px[0]) / scale64 * 64.0).round();
    let vh = (f64::from(view_size_px[1]) / scale64 * 64.0).round();
    if !(0.0..=f64::from(u32::MAX)).contains(&vw) || !(0.0..=f64::from(u32::MAX)).contains(&vh) {
        return Err(PlaytestError::InvalidCoordinate(format!(
            "view_size {:?} exceeds u32 1/64-pt range",
            view_size_px
        )));
    }
    Ok(Pointer {
        position: [sx as i32, sy as i32],
        view_size: [vw as u32, vh as u32],
        view: view.0,
        phase,
        ray: None,
    })
}

fn clipped_center(rect_px: [f32; 4], view_size_px: [u32; 2]) -> Option<[f32; 2]> {
    let w = view_size_px[0] as f32;
    let h = view_size_px[1] as f32;
    let x0 = rect_px[0].clamp(0.0, w);
    let y0 = rect_px[1].clamp(0.0, h);
    let x1 = rect_px[2].clamp(0.0, w);
    let y1 = rect_px[3].clamp(0.0, h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some([(x0 + x1) * 0.5, (y0 + y1) * 0.5])
}

fn eval_threshold(
    facts: Option<&OrderedMap<String, FactValue>>,
    key: &str,
    cmp: Cmp,
    target: &FactValue,
) -> Option<StopReason> {
    let actual = facts?.get(&key.to_string())?;
    let matched = match (actual, target) {
        (FactValue::Int(a), FactValue::Int(b)) => cmp.matches(*a, *b),
        (FactValue::Milli(a), FactValue::Milli(b)) => cmp.matches(*a, *b),
        _ => false,
    };
    matched.then(|| StopReason::FactThreshold {
        key: key.to_string(),
        value: actual.clone(),
    })
}

fn eval_level_stop(
    stop: &StopOn,
    paused: bool,
    facts: Option<&OrderedMap<String, FactValue>>,
) -> Option<StopReason> {
    match stop {
        StopOn::PausedIs(want) if paused == *want => Some(StopReason::PausedBecame(*want)),
        StopOn::FactThreshold { key, cmp, value } => eval_threshold(facts, key, *cmp, value),
        StopOn::Any(list) => list.iter().find_map(|s| eval_level_stop(s, paused, facts)),
        _ => None,
    }
}

fn eval_post_tick_stop(
    stop: &StopOn,
    stepped: u64,
    tick: Tick,
    paused: bool,
    tick_events: &[String],
    baseline: Option<&OrderedMap<String, FactValue>>,
    facts_now: Option<&OrderedMap<String, FactValue>>,
) -> Option<StopReason> {
    match stop {
        StopOn::Ticks(n) if stepped >= *n => Some(StopReason::CompletedSteps),
        StopOn::Event(want) if tick_events.iter().any(|e| e == want) => Some(StopReason::Event {
            name: want.clone(),
            tick,
        }),
        StopOn::PausedIs(want) if paused == *want => Some(StopReason::PausedBecame(*want)),
        StopOn::FactChanged(key) => {
            let k = key.to_string();
            let before = baseline.and_then(|m| m.get(&k)).cloned();
            let after = facts_now.and_then(|m| m.get(&k)).cloned();
            (before != after).then_some(StopReason::FactChanged {
                key: k,
                before,
                after,
            })
        }
        StopOn::FactThreshold { key, cmp, value } => eval_threshold(facts_now, key, *cmp, value),
        StopOn::Any(list) => list.iter().find_map(|s| {
            eval_post_tick_stop(s, stepped, tick, paused, tick_events, baseline, facts_now)
        }),
        _ => None,
    }
}

fn compute_facts_delta(
    prev: Option<&(Tick, OrderedMap<String, FactValue>)>,
    now: &OrderedMap<String, FactValue>,
) -> FactsDelta {
    let mut added = Vec::new();
    let mut changed = Vec::new();
    let mut removed = Vec::new();
    let since_tick = prev.map(|(t, _)| *t);
    match prev {
        None => {
            for (k, v) in now.iter() {
                added.push((k.clone(), v.clone()));
            }
        }
        Some((_, old)) => {
            for (k, v) in now.iter() {
                match old.get(k) {
                    None => added.push((k.clone(), v.clone())),
                    Some(ov) if ov != v => changed.push((k.clone(), ov.clone(), v.clone())),
                    _ => {}
                }
            }
            for (k, _) in old.iter() {
                if now.get(k).is_none() {
                    removed.push(k.clone());
                }
            }
        }
    }
    FactsDelta {
        since_tick,
        added,
        changed,
        removed,
    }
}
