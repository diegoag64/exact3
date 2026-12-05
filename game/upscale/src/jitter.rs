//! 1-based Halton(2, 3) sub-pixel jitter and universal column-major `[f32; 16]`
//! clip-space jitter application (LLP 1183.028).

use crate::config::ResolvedScale;
use exact_game_core::math::ceil;

/// Evaluates the radical inverse of `index` in integer `base` (`base >= 2`).
///
/// Temporal upscalers use 1-based indices (`index >= 1`) so phase 0 is non-zero
/// and avoids resting on pixel centers.
pub fn halton(mut index: u32, base: u32) -> f32 {
    debug_assert!(base >= 2);
    let mut f = 1.0_f32;
    let mut r = 0.0_f32;
    let base_f = base as f32;
    while index > 0 {
        f /= base_f;
        r += f * (index % base) as f32;
        index /= base;
    }
    r
}

/// Recommended jitter cycle length for an upscale ratio (`ceil(8 * ratio^2)`, clamped to `8..=64`).
pub fn phase_count(ratio: f32) -> u32 {
    let clamped = if ratio.is_finite() && ratio > 0.0 {
        ratio
    } else {
        1.0
    };
    (ceil(8.0 * clamped * clamped) as u32).clamp(8, 64)
}

/// Returns 1-based Halton(2, 3) sub-pixel jitter in render-pixel units `[-0.5, +0.5]`,
/// with `+x` right and `+y` down (top-left pixel coordinates).
pub fn halton_jitter_px(frame_index: u32, phase_count: u32) -> [f32; 2] {
    let count = phase_count.max(1);
    let idx = (frame_index % count) + 1;
    [halton(idx, 2) - 0.5, halton(idx, 3) - 0.5]
}

/// Converts render-pixel jitter `(jx, jy)` (`+y` down) into WebGPU/Exact3 clip-space
/// NDC offset (`+x` right, `+y` up).
pub fn jitter_ndc(jitter_px: [f32; 2], render_size: [u32; 2]) -> [f32; 2] {
    let rw = render_size[0].max(1) as f32;
    let rh = render_size[1].max(1) as f32;
    [jitter_px[0] * 2.0 / rw, -jitter_px[1] * 2.0 / rh]
}

/// Applies clip-space jitter `[dx, dy]` to any column-major `[f32; 16]` projection
/// or view-projection matrix by left-multiplying rows 0 and 1 with `row 3`:
///
/// `x' = x + dx * w`, `y' = y + dy * w`.
///
/// Exact for perspective, orthographic, and combined `VP` matrices, composes
/// directly with `Lens::with_shift`, and preserves `-0.0` bit identity when a
/// component of `jitter_ndc` is zero.
pub fn apply_jitter(vp: &[f32; 16], jitter_ndc: [f32; 2]) -> [f32; 16] {
    let mut out = *vp;
    let [dx, dy] = jitter_ndc;
    if dx == 0.0 && dy == 0.0 {
        return out;
    }
    for col in 0..4 {
        let w = out[col * 4 + 3];
        if dx != 0.0 {
            out[col * 4] += dx * w;
        }
        if dy != 0.0 {
            out[col * 4 + 1] += dy * w;
        }
    }
    out
}

/// Resolved jitter parameters for one rendered frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JitterFrame {
    pub frame_index: u32,
    pub phase_count: u32,
    /// Sub-pixel offset in render pixels (`[-0.5, +0.5]`, `+y` down).
    pub jitter_px: [f32; 2],
    /// Equivalent clip-space NDC offset (`+y` up).
    pub jitter_ndc: [f32; 2],
}

impl JitterFrame {
    pub fn for_frame(frame_index: u32, scale: &ResolvedScale) -> Self {
        let jitter_px = halton_jitter_px(frame_index, scale.phase_count);
        let jitter_ndc = jitter_ndc(jitter_px, scale.render_size);
        Self {
            frame_index,
            phase_count: scale.phase_count,
            jitter_px,
            jitter_ndc,
        }
    }

    pub fn apply_to_vp(&self, unjittered_vp: &[f32; 16]) -> [f32; 16] {
        apply_jitter(unjittered_vp, self.jitter_ndc)
    }
}
