//! What a game's shelving callback holds of a renderer: the producers it adds,
//! and nothing of the device's lifetime. A new generation, and the target format
//! that changes only with one, are the host session's: the session has queued
//! attachments in the generation and format the renderer holds.
//!
//! A renderer's own calls compile:
//!
//! ```
//! # #[cfg(not(target_arch = "wasm32"))]
//! fn lifetime(r: &mut exact_game_render_core::Renderer) {
//!     r.rebuild(0);
//!     let _ = r.rebuild_for(1, exact_gpu_device::Format::Bgra8Unorm);
//!     let _ = r.set_target_format(exact_gpu_device::Format::Bgra8Unorm);
//! }
//! ```
//!
//! and none of them on what a shelving callback holds:
//!
//! ```compile_fail
//! fn rebuild(r: &mut exact_game_render_core::Adding<'_>) {
//!     r.rebuild(0);
//! }
//! ```
//!
//! ```compile_fail
//! fn rebuild_for(r: &mut exact_game_render_core::Adding<'_>) {
//!     let _ = r.rebuild_for(1, exact_gpu_device::Format::Bgra8Unorm);
//! }
//! ```
//!
//! ```compile_fail
//! fn retarget(r: &mut exact_game_render_core::Adding<'_>) {
//!     let _ = r.set_target_format(exact_gpu_device::Format::Bgra8Unorm);
//! }
//! ```

use crate::{Producer, Renderer};

/// Adds a game's producers to a renderer whose device lifetime its session owns:
/// it rebuilds nothing and sets no target format.
pub struct Adding<'a>(&'a mut Renderer);

impl<'a> Adding<'a> {
    /// What adds producers to `renderer`, and does nothing else to it.
    pub fn new(renderer: &'a mut Renderer) -> Self {
        Adding(renderer)
    }

    /// Adds `producer`, as [`Renderer::add`] does, panicking where it panics.
    #[inline]
    pub fn add<P: Producer>(&mut self, producer: P) {
        self.0.add(producer);
    }

    /// The GPU capabilities granted to this renderer (`Renderer::capabilities`).
    #[inline]
    pub fn capabilities(&self) -> exact_gpu_device::Capabilities {
        self.0.capabilities()
    }
}
