use crate::wire::{WireMessage, MAX_PLAYERS};
use exact_game_core::Player;

/// Opaque FIFO room router that assigns slots and forwards bytes without
/// parsing any game state (LLP 1183.008.006 M4).
#[derive(Clone, Debug)]
pub struct RelayRoom {
    active: [bool; MAX_PLAYERS],
    watchers: Vec<u32>,
    next_watcher_id: u32,
}

impl Default for RelayRoom {
    fn default() -> Self {
        Self::new()
    }
}

impl RelayRoom {
    pub fn new() -> Self {
        Self {
            active: [false; MAX_PLAYERS],
            watchers: Vec::new(),
            next_watcher_id: 100,
        }
    }

    /// Assigns the lowest free player slot `0..4`, or `None` if room is full.
    pub fn join_player(&mut self) -> Option<Player> {
        for (i, slot) in self.active.iter_mut().enumerate() {
            if !*slot {
                *slot = true;
                return Some(Player(i as u8));
            }
        }
        None
    }

    /// Attaches a confirmed-only watcher (holds no player slot).
    pub fn join_watcher(&mut self) -> u32 {
        let id = self.next_watcher_id;
        self.next_watcher_id += 1;
        self.watchers.push(id);
        id
    }

    /// Designates the lowest active player slot to serve a join snapshot.
    pub fn snapshot_host(&self) -> Option<Player> {
        self.active
            .iter()
            .enumerate()
            .find(|(_, &on)| on)
            .map(|(i, _)| Player(i as u8))
    }

    /// Marks `player` disconnected and returns the in-band FIFO `PeerDropped`
    /// packet bytes so all peers cut over on the exact same prefix.
    pub fn drop_player(&mut self, player: Player) -> Option<Vec<u8>> {
        let idx = usize::from(player.0);
        if idx >= MAX_PLAYERS || !self.active[idx] {
            return None;
        }
        self.active[idx] = false;
        WireMessage::PeerDropped { player }.encode_bytes().ok()
    }

    pub fn active_players(&self) -> Vec<Player> {
        self.active
            .iter()
            .enumerate()
            .filter(|(_, &on)| on)
            .map(|(i, _)| Player(i as u8))
            .collect()
    }

    pub fn watchers(&self) -> &[u32] {
        &self.watchers
    }
}

/// Deterministic network simulation parameters (fixed-width `u64` splitmix64).
#[derive(Clone, Copy, Debug)]
pub struct RelayConfig {
    pub base_delay: u64,
    pub jitter: u64,
    pub seed: u64,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            base_delay: 2,
            jitter: 1,
            seed: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

#[derive(Clone, Debug)]
struct InFlight {
    deliver_at: u64,
    seq: u64,
    to: u32,
    bytes: Vec<u8>,
}

/// Deterministic in-memory FIFO relay with configurable latency, jitter,
/// per-peer stalls, and in-band disconnects for multi-peer acceptance tests.
pub struct SimulatedRelay {
    pub room: RelayRoom,
    cfg: RelayConfig,
    now: u64,
    seq: u64,
    rng: u64,
    stalled: [u64; MAX_PLAYERS],
    last_deliver_for_pair: [(u64, u64); MAX_PLAYERS * MAX_PLAYERS],
    queue: Vec<InFlight>,
}

impl SimulatedRelay {
    pub fn new(cfg: RelayConfig) -> Self {
        Self {
            room: RelayRoom::new(),
            cfg,
            now: 0,
            seq: 0,
            rng: cfg.seed,
            stalled: [0; MAX_PLAYERS],
            last_deliver_for_pair: [(0, 0); MAX_PLAYERS * MAX_PLAYERS],
            queue: Vec::new(),
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Stalls outbound delivery from `player` until `now + ticks`.
    pub fn stall_player(&mut self, player: Player, ticks: u64) {
        if usize::from(player.0) < MAX_PLAYERS {
            self.stalled[usize::from(player.0)] = self.now.saturating_add(ticks);
        }
    }

    /// Broadcasts an opaque packet from `from` to every other active player and all watchers,
    /// preserving strict per-sender FIFO delivery order.
    pub fn broadcast_from(&mut self, from: Player, bytes: Vec<u8>) {
        let targets: Vec<u32> = self
            .room
            .active_players()
            .into_iter()
            .filter(|&p| p != from)
            .map(|p| u32::from(p.0))
            .chain(self.room.watchers().iter().copied())
            .collect();
        let stall_until = self.stalled[usize::from(from.0)];
        for to in targets {
            let jitter = if self.cfg.jitter > 0 {
                self.next_u64() % (self.cfg.jitter + 1)
            } else {
                0
            };
            let mut deliver_at = self
                .now
                .max(stall_until)
                .saturating_add(self.cfg.base_delay + jitter);
            if (to as usize) < MAX_PLAYERS {
                let pair = usize::from(from.0) * MAX_PLAYERS + (to as usize);
                deliver_at = deliver_at.max(self.last_deliver_for_pair[pair].0);
                self.last_deliver_for_pair[pair].0 = deliver_at;
            }
            self.seq += 1;
            self.queue.push(InFlight {
                deliver_at,
                seq: self.seq,
                to,
                bytes: bytes.clone(),
            });
        }
    }

    /// Drops `player` in-band over FIFO order to every remaining active player and watcher.
    pub fn disconnect_player(&mut self, player: Player) {
        let Some(bytes) = self.room.drop_player(player) else {
            return;
        };
        let targets: Vec<u32> = self
            .room
            .active_players()
            .into_iter()
            .map(|p| u32::from(p.0))
            .chain(self.room.watchers().iter().copied())
            .collect();
        for to in targets {
            let mut deliver_at = self.now.saturating_add(self.cfg.base_delay);
            if (to as usize) < MAX_PLAYERS {
                let pair = usize::from(player.0) * MAX_PLAYERS + (to as usize);
                deliver_at = deliver_at.max(self.last_deliver_for_pair[pair].0);
                self.last_deliver_for_pair[pair].0 = deliver_at;
            }
            self.seq += 1;
            self.queue.push(InFlight {
                deliver_at,
                seq: self.seq,
                to,
                bytes: bytes.clone(),
            });
        }
    }

    /// Advances the relay clock by 1 tick.
    pub fn tick(&mut self) {
        self.now += 1;
    }

    /// Drains all packets ready for `endpoint` (player index `0..4` or watcher id) in FIFO order.
    pub fn drain_for(&mut self, endpoint: u32) -> Vec<Vec<u8>> {
        let mut ready = Vec::new();
        let mut kept = Vec::new();
        for item in self.queue.drain(..) {
            if item.to == endpoint && item.deliver_at <= self.now {
                ready.push(item);
            } else {
                kept.push(item);
            }
        }
        self.queue = kept;
        exact_game_data::shared_sort_by(&mut ready, |a, b| {
            a.deliver_at.cmp(&b.deliver_at).then(a.seq.cmp(&b.seq))
        });
        ready.into_iter().map(|i| i.bytes).collect()
    }
}
