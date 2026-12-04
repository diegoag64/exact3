use crate::cues::{CueAction, CueReconciler};
use crate::wire::{PostInput, WireMessage, MAX_PLAYERS};
use exact_game_core::{Delivery, InputEvent, Outbound, Player, Policy, Sim, Tick};
use exact_game_data::KeyMap;
use exact_game_replay::{Frame, Rollback};

/// Rollback multiplayer session settings.
#[derive(Clone, Copy, Debug)]
pub struct NetConfig {
    pub local_player: Option<Player>,
    pub active_mask: [bool; MAX_PLAYERS],
    pub window: u64,
    pub input_delay: u64,
    pub hash_interval: u64,
    /// Seeded faults for acceptance verification (all false in production).
    pub fault_gap_confirmed: bool,
    pub fault_desync_silent: bool,
}

impl NetConfig {
    pub fn for_players(local: Option<Player>, player_count: usize, window: u64) -> Self {
        let mut active_mask = [false; MAX_PLAYERS];
        for slot in active_mask.iter_mut().take(player_count.min(MAX_PLAYERS)) {
            *slot = true;
        }
        Self {
            local_player: local,
            active_mask,
            window: window.max(2),
            input_delay: 0,
            hash_interval: 60,
            fault_gap_confirmed: false,
            fault_desync_silent: false,
        }
    }
}

/// Refusals returned by [`RollbackNetSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    WindowFull {
        frontier: Tick,
        confirmed: Option<Tick>,
    },
    InvalidWire(String),
    Replay(String),
    WatcherCannotSend,
}

/// High-level events produced by [`RollbackNetSession`].
#[derive(Clone, Debug, PartialEq)]
pub enum NetEvent {
    Confirmed {
        tick: Tick,
        hash: u64,
    },
    Desync {
        tick: Tick,
        local_hash: u64,
        peer: Player,
        peer_hash: u64,
    },
    PeerDropped {
        player: Player,
        cutover_tick: Tick,
    },
    Cue(CueAction),
}

/// Deterministic 2–4 player rollback session over [`exact_game_replay::Rollback`].
pub struct RollbackNetSession {
    rollback: Rollback,
    cfg: NetConfig,
    delivery: Delivery,
    active: [bool; MAX_PLAYERS],
    received_through: [Option<Tick>; MAX_PLAYERS],
    /// Buffered per-slot ticks awaiting contiguous confirmation (zero `BTreeMap`).
    buffered: [KeyMap<u64, Vec<InputEvent>>; MAX_PLAYERS],
    confirmed_tick: Option<Tick>,
    confirmed_hashes: KeyMap<u64, u64>,
    remote_hashes: KeyMap<u64, Vec<(Player, u64)>>,
    pub total_resimulated_ticks: u64,
    cues: CueReconciler,
    events: Vec<NetEvent>,
}

impl RollbackNetSession {
    pub fn new(sim: Sim, cfg: NetConfig) -> Self {
        let delivery = Delivery::new(sim.lifetime());
        let base_tick = sim.tick();
        let initial_confirmed = base_tick.0.checked_sub(1).map(Tick);
        let rollback = Rollback::with_window(sim, cfg.window);
        Self {
            rollback,
            cfg,
            delivery,
            active: cfg.active_mask,
            received_through: [initial_confirmed; MAX_PLAYERS],
            buffered: [KeyMap::new(), KeyMap::new(), KeyMap::new(), KeyMap::new()],
            confirmed_tick: initial_confirmed,
            confirmed_hashes: KeyMap::new(),
            remote_hashes: KeyMap::new(),
            total_resimulated_ticks: 0,
            cues: CueReconciler::new(),
            events: Vec::new(),
        }
    }

    pub fn with_cue_reconciler(mut self, cues: CueReconciler) -> Self {
        self.cues = cues;
        self
    }

    pub fn sim(&self) -> &Sim {
        self.rollback.sim()
    }

    pub fn frontier(&self) -> Tick {
        self.rollback.frontier()
    }

    pub fn confirmed_tick(&self) -> Option<Tick> {
        self.confirmed_tick
    }

    pub fn confirmed_hash(&self, tick: Tick) -> Option<u64> {
        self.confirmed_hashes.get(tick.0).copied()
    }

    pub fn drain_events(&mut self) -> Vec<NetEvent> {
        std::mem::take(&mut self.events)
    }

    /// Signed frame advantage of the local frontier over the slowest active remote peer.
    pub fn frame_advantage(&self) -> i128 {
        let local = i128::from(self.rollback.frontier().0);
        let mut min_remote: Option<i128> = None;
        for (i, &on) in self.active.iter().enumerate() {
            if !on || self.cfg.local_player == Some(Player(i as u8)) {
                continue;
            }
            let r = self.received_through[i].map_or(-1_i128, |t| i128::from(t.0));
            min_remote = Some(min_remote.map_or(r, |m| m.min(r)));
        }
        min_remote.map_or(0, |m| local - (m + 1))
    }

    /// Returns whether the local peer may advance another speculative tick without
    /// risking checkpoint eviction (`frontier <= next_unconfirmed + window - 1`).
    pub fn can_advance(&self) -> bool {
        let next_unconfirmed = self.confirmed_tick.map_or(0, |t| t.0 + 1);
        let max_frontier = next_unconfirmed.saturating_add(self.cfg.window.saturating_sub(1));
        self.rollback.frontier().0 <= max_frontier
    }

    /// Submits local input for the current frontier tick (plus `input_delay`),
    /// steps the speculative simulation by 1 tick, reconciles speculative cues,
    /// and returns encoded wire packet(s) to broadcast.
    pub fn step_local(
        &mut self,
        mut local_events: Vec<InputEvent>,
    ) -> Result<Vec<Vec<u8>>, NetError> {
        let Some(local) = self.cfg.local_player else {
            return Err(NetError::WatcherCannotSend);
        };
        if !self.can_advance() {
            return Err(NetError::WindowFull {
                frontier: self.rollback.frontier(),
                confirmed: self.confirmed_tick,
            });
        }
        let frontier = self.rollback.frontier();
        let target_tick = Tick(frontier.0.saturating_add(self.cfg.input_delay));
        for ev in &mut local_events {
            ev.player = local;
            ev.at = target_tick;
        }
        let wire = WireMessage::Input {
            player: local,
            tick: target_tick,
            events: local_events.clone(),
        };
        let encoded = wire.encode_bytes().map_err(NetError::InvalidWire)?;

        // Buffer our own input (supports non-zero input_delay cleanly).
        self.buffered[usize::from(local.0)].set(target_tick.0, local_events);
        self.advance_contiguous_through(local);

        // Collect all non-empty player frames already known at `frontier`.
        let mut frames = Vec::new();
        for i in 0..MAX_PLAYERS {
            if let Some(evs) = self.buffered[i].get(frontier.0) {
                if !evs.is_empty() {
                    frames.push(Frame::Player {
                        player: Player(i as u8),
                        tick: frontier,
                        ordinal: u64::from(i as u8),
                        events: evs.clone(),
                    });
                }
            }
        }
        let report = self
            .rollback
            .advance(frames)
            .map_err(|e| NetError::Replay(format!("{e:?}")))?;
        self.total_resimulated_ticks += report.resimulated_ticks;

        let mut outbound = vec![encoded];
        self.try_confirm(&mut outbound)?;
        self.reconcile_speculative_cues();
        Ok(outbound)
    }

    /// Advances a confirmed-only watcher up to the latest confirmed tick.
    pub fn step_watcher(&mut self) -> Result<(), NetError> {
        let mut dummy = Vec::new();
        // Advance watcher frontier while every active slot has input at `frontier`.
        loop {
            let f = self.rollback.frontier();
            let all_present = (0..MAX_PLAYERS)
                .filter(|&i| self.active[i])
                .all(|i| self.received_through[i].is_some_and(|t| t >= f));
            if !all_present {
                break;
            }
            let mut frames = Vec::new();
            for i in 0..MAX_PLAYERS {
                if let Some(evs) = self.buffered[i].get(f.0) {
                    if !evs.is_empty() {
                        frames.push(Frame::Player {
                            player: Player(i as u8),
                            tick: f,
                            ordinal: u64::from(i as u8),
                            events: evs.clone(),
                        });
                    }
                }
            }
            self.rollback
                .advance(frames)
                .map_err(|e| NetError::Replay(format!("{e:?}")))?;
            self.try_confirm(&mut dummy)?;
        }
        Ok(())
    }

    /// Ingests an opaque wire packet from the relay and returns any outbound
    /// follow-up packets (such as periodic `HashCheck`).
    pub fn receive_packet(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, NetError> {
        let msg = WireMessage::decode_bytes(bytes).map_err(NetError::InvalidWire)?;
        let mut outbound = Vec::new();
        match msg {
            WireMessage::Input {
                player,
                tick,
                events,
            } => {
                let idx = usize::from(player.0);
                // Ignore duplicate retransmits at or before confirmed_tick.
                if self.confirmed_tick.is_some_and(|c| tick <= c) {
                    return Ok(outbound);
                }
                self.buffered[idx].set(tick.0, events.clone());
                if self.cfg.fault_gap_confirmed {
                    self.received_through[idx] =
                        Some(self.received_through[idx].map_or(tick, |prev| prev.max(tick)));
                } else {
                    self.advance_contiguous_through(player);
                }
                // Crucial M2 rule: quiet late ticks (`events.is_empty()`) confirm with ZERO
                // rollback/resimulation! Only feed non-empty frames for ticks already simulated.
                if !events.is_empty() && tick < self.rollback.frontier() {
                    let frame = Frame::Player {
                        player,
                        tick,
                        ordinal: u64::from(player.0),
                        events,
                    };
                    let report = self
                        .rollback
                        .receive(frame)
                        .map_err(|e| NetError::Replay(format!("{e:?}")))?;
                    self.total_resimulated_ticks += report.resimulated_ticks;
                }
                self.try_confirm(&mut outbound)?;
                self.reconcile_speculative_cues();
            }
            WireMessage::HashCheck { player, tick, hash } => {
                let list = self.remote_hashes.get_mut(tick.0);
                if let Some(entries) = list {
                    entries.push((player, hash));
                } else {
                    self.remote_hashes.set(tick.0, vec![(player, hash)]);
                }
                self.check_hash_at(tick);
            }
            WireMessage::PeerDropped { player } => {
                let idx = usize::from(player.0);
                if self.active[idx] {
                    self.active[idx] = false;
                    let cutover = Tick(self.received_through[idx].map_or(0, |t| t.0 + 1));
                    self.events.push(NetEvent::PeerDropped {
                        player,
                        cutover_tick: cutover,
                    });
                    self.try_confirm(&mut outbound)?;
                }
            }
            WireMessage::JoinRequest { .. } | WireMessage::JoinSnapshot { .. } => {}
        }
        Ok(outbound)
    }

    /// Exports a `JoinSnapshot` at the latest confirmed tick so a late joiner
    /// or rejoining peer can catch up deterministically.
    pub fn export_join_snapshot(&self, assigned: Option<Player>) -> Result<Vec<u8>, NetError> {
        let confirmed = self
            .confirmed_tick
            .ok_or_else(|| NetError::Replay("no confirmed tick available yet".into()))?;
        let boundary = Tick(confirmed.0 + 1);
        let ckpt = self
            .rollback
            .checkpoint(boundary)
            .ok_or_else(|| NetError::Replay("confirmed boundary checkpoint unavailable".into()))?;
        let save_bytes = ckpt.open().save();
        let mut post_inputs = Vec::new();
        for t in (confirmed.0 + 1)..self.rollback.frontier().0 {
            for i in 0..MAX_PLAYERS {
                if let Some(evs) = self.buffered[i].get(t) {
                    post_inputs.push(PostInput {
                        player: Player(i as u8),
                        tick: Tick(t),
                        events: evs.clone(),
                    });
                }
            }
        }
        WireMessage::JoinSnapshot {
            assigned,
            confirmed_tick: confirmed,
            save_bytes,
            post_inputs,
        }
        .encode_bytes()
        .map_err(NetError::InvalidWire)
    }

    fn advance_contiguous_through(&mut self, player: Player) {
        let idx = usize::from(player.0);
        loop {
            let next = self.received_through[idx].map_or(0, |t| t.0 + 1);
            if self.buffered[idx].get(next).is_some() {
                self.received_through[idx] = Some(Tick(next));
            } else {
                break;
            }
        }
    }

    fn try_confirm(&mut self, outbound: &mut Vec<Vec<u8>>) -> Result<(), NetError> {
        let frontier = self.rollback.frontier();
        if frontier.0 == 0 {
            return Ok(());
        }
        let max_simul = Tick(frontier.0 - 1);
        let mut min_through: Option<Tick> = None;
        for (i, &on) in self.active.iter().enumerate() {
            if !on {
                continue;
            }
            match self.received_through[i] {
                None => return Ok(()),
                Some(t) => min_through = Some(min_through.map_or(t, |m| m.min(t))),
            }
        }
        let Some(target) = min_through.map(|t| t.min(max_simul)) else {
            return Ok(());
        };
        if self.confirmed_tick.is_some_and(|c| target <= c) {
            return Ok(());
        }

        let start = self.confirmed_tick.map_or(0, |c| c.0 + 1);
        for t in start..=target.0 {
            let tick = Tick(t);
            let boundary = Tick(t + 1);
            let hash = self
                .rollback
                .checkpoint(boundary)
                .map(|c| c.open().hash())
                .unwrap_or_else(|| self.rollback.sim().hash());
            self.confirmed_hashes.set(t, hash);
            self.events.push(NetEvent::Confirmed { tick, hash });
            self.check_hash_at(tick);
            if self.cfg.hash_interval > 0 && (t + 1) % self.cfg.hash_interval == 0 {
                if let Some(local) = self.cfg.local_player {
                    let pkt = WireMessage::HashCheck {
                        player: local,
                        tick,
                        hash,
                    }
                    .encode_bytes()
                    .map_err(NetError::InvalidWire)?;
                    outbound.push(pkt);
                }
            }
        }

        self.rollback
            .confirm(target)
            .map_err(|e| NetError::Replay(format!("{e:?}")))?;
        self.confirmed_tick = Some(target);

        // Drain newly confirmed cues from Sim::deliver without double-playing already played speculative cues.
        if let Ok(delivered) = self.rollback.deliver(&mut self.delivery, Policy::Live) {
            let confirmed_cues: Vec<_> = delivered
                .into_iter()
                .filter_map(|o| match o {
                    Outbound::Cue(c) | Outbound::Replayed(c) => Some(c),
                    Outbound::Message(_) => None,
                })
                .collect();
            for cue in self.cues.filter_confirmed(&confirmed_cues, target) {
                self.events.push(NetEvent::Cue(CueAction::Play(cue)));
            }
        }

        // Prune confirmed buffered inputs.
        for buf in &mut self.buffered {
            buf.retain(|t, _| t > target.0);
        }
        Ok(())
    }

    fn check_hash_at(&mut self, tick: Tick) {
        if self.cfg.fault_desync_silent {
            return;
        }
        let Some(&local_hash) = self.confirmed_hashes.get(tick.0) else {
            return;
        };
        let Some(remotes) = self.remote_hashes.get(tick.0) else {
            return;
        };
        for &(peer, peer_hash) in remotes {
            if peer_hash != local_hash {
                self.events.push(NetEvent::Desync {
                    tick,
                    local_hash,
                    peer,
                    peer_hash,
                });
            }
        }
    }

    fn reconcile_speculative_cues(&mut self) {
        let confirmed = self.confirmed_tick.unwrap_or(Tick(0));
        let pending = self.rollback.sim().pending_cues();
        for action in self
            .cues
            .reconcile(&pending, confirmed, self.rollback.frontier())
        {
            self.events.push(NetEvent::Cue(action));
        }
    }
}
