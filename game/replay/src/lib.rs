//! Confirmed recordings, ordered player frames, replay and bounded rollback.

#![forbid(unsafe_code)]

mod capsule;
mod codec;
mod events;
mod recorder;
mod replay;
mod rollback;
mod search;
mod text;
pub use capsule::{Capsule, Error, Frame, Header, Record, HASH_INTERVAL_CEILING};
pub use recorder::Recorder;
pub use replay::{replay_recording, Replay, CHECKPOINT_INTERVAL};
pub use rollback::{Rollback, RollbackReport};
pub use search::{first_divergence, first_divergence_against, Divergence, Probe};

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
#[path = "../tests/fix2.rs"]
mod fix2;
#[cfg(test)]
#[path = "../tests/fix3.rs"]
mod fix3;

#[cfg(test)]
#[path = "../tests/input.rs"]
mod input;
