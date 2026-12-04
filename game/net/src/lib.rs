//! Opt-in deterministic rollback multiplayer over `exact-game-replay::Rollback`
//! (LLP 1183.022, LLP 1183.008.006).
//!
//! Games that do not depend on `exact-game-net` link zero bytes of it.
//! Uses `exact_game_data::{KeyMap, KeySet}` (no `BTreeMap`/`HashMap`) for full
//! web delivery ledger compliance.
#![forbid(unsafe_code)]

mod cues;
mod relay;
mod session;
mod wire;

pub use cues::{CueAction, CueReconciler};
pub use relay::{RelayConfig, RelayRoom, SimulatedRelay};
pub use session::{NetConfig, NetError, NetEvent, RollbackNetSession};
pub use wire::{PostInput, WireMessage, MAX_EVENTS_PER_TICK, MAX_PLAYERS, MAX_WIRE_BYTES};
