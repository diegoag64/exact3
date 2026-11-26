//! Confirmed recordings, ordered player frames, replay and bounded rollback.

#![forbid(unsafe_code)]

mod capsule;
mod cause;
mod codec;
mod events;
mod history;
mod keeper;
mod recorder;
mod refusal;
mod replay;
mod rollback;
mod rule;
mod search;
mod text;
pub use capsule::{Capsule, Error, Frame, Header, Record, HASH_INTERVAL_CEILING};
pub use codec::MAX_CAPSULE_BYTES;
pub use history::{Held, History, Sink, CHECKPOINT_BYTES, HISTORY_CAP, SPILL_BYTES};
pub use recorder::{Recorder, POLICY_HASH_EVERY};
pub use replay::{replay_recording, Replay, CHECKPOINT_CAP, CHECKPOINT_INTERVAL};
pub use rollback::{Rollback, RollbackReport};
pub use rule::{Policy, Supply};
pub use search::{first_divergence, first_divergence_against, Divergence, Probe};
pub use text::MAX_CAPSULE_TEXT;

#[cfg(test)]
#[path = "../tests/faults.rs"]
mod faults;
#[cfg(test)]
use faults::Fault;
macro_rules! fault {
    ($value:expr, $variant:ident) => {{
        #[cfg(test)]
        {
            $value.fault == crate::Fault::$variant
        }
        #[cfg(not(test))]
        {
            false
        }
    }};
}
pub(crate) use fault;
#[cfg(test)]
#[path = "../tests/acceptance.rs"]
mod acceptance;

#[cfg(test)]
#[path = "../tests/budget.rs"]
mod budget;

#[cfg(test)]
#[path = "../tests/contract.rs"]
mod contract;

#[cfg(test)]
#[path = "../tests/fix2.rs"]
mod fix2;
#[cfg(test)]
#[path = "../tests/fix3.rs"]
mod fix3;

#[cfg(test)]
#[path = "../tests/history.rs"]
mod history_checks;

#[cfg(test)]
#[path = "../tests/input.rs"]
mod input;

#[cfg(test)]
#[path = "../tests/limits.rs"]
mod limits;

#[cfg(test)]
#[path = "../tests/refusals.rs"]
mod refusals;

#[cfg(test)]
#[path = "../tests/round.rs"]
mod round;

#[cfg(test)]
#[path = "../tests/rollback_refusal.rs"]
mod rollback_refusal;
