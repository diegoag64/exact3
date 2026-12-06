//! Rebuild as a page calls it; natively, a host's own parts of a session.

use crate::{Refusal, Session, ViewStorage};

#[cfg(not(target_arch = "wasm32"))]
mod native;

impl<V: ViewStorage> Session<V> {
    /// After a lost device: every resource is made again in `generation`, and a
    /// session given a catalogue arrives again until the device holds every row
    /// of `start`. Refuses a generation no later than the one it holds.
    #[inline]
    pub fn rebuild(&mut self, generation: u32) -> Result<(), Refusal> {
        self.rebuild_inner(generation, |renderer, generation| {
            renderer.rebuild(generation);
            Ok(())
        })
    }
}
