//! Attach, resize and rebuild as a page calls them, with none of a host-owned
//! surface's optional parts (safe-area insets, a target format), which fold
//! away; natively, those parts.

use crate::core::ViewId;
use crate::{Refusal, Session};

#[cfg(not(target_arch = "wasm32"))]
mod native;

impl Session {
    /// Attaches a view of `[width, height]` points at `scale` pixels a point, and
    /// makes its target before the next frame: the target's pixels.
    #[inline]
    pub fn attach(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
    ) -> Result<[u32; 2], Refusal> {
        self.attach_inner(id, points, scale, None)
    }

    /// Follows a new size or scale: the old target is retired in submission order,
    /// and a new one made before the next frame draws to it; the target's pixels.
    /// The size and scale a view has already are no work.
    #[inline]
    pub fn resize(
        &mut self,
        id: ViewId,
        points: [f32; 2],
        scale: f32,
    ) -> Result<[u32; 2], Refusal> {
        self.resize_inner(id, points, scale, None)
    }

    /// After a lost device: every resource is made again in `generation`, and a
    /// session given a catalogue arrives again until the device holds every row
    /// of `start`. Refuses a generation no later than the one it holds.
    #[inline]
    pub fn rebuild(&mut self, generation: u32) -> Result<(), Refusal> {
        self.rebuild_inner(generation, |_| {})
    }

    /// A page's views keep no insets and its targets the one format.
    #[cfg(target_arch = "wasm32")]
    #[inline(always)]
    pub(crate) fn inset(&mut self, _: usize, _: Option<crate::core::Insets>) -> bool {
        false
    }

    #[cfg(target_arch = "wasm32")]
    #[inline(always)]
    pub(crate) fn target_format(&self) -> exact_gpu_device::Format {
        exact_game_render_core::TARGET_FORMAT
    }
}
