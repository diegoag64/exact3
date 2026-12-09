//! Depth-target declarations and per-frame camera/tile fitting (`LLP 1232.004`).

use crate::schedule::validate_tile_rect;
use exact_game_core::ViewId;

/// Maximum tiled depth raster passes a single frame may fit across tiled depth targets.
pub(crate) const MAX_TILES: usize = 64;

/// Per-target depth pass declaration owned by a registered producer (`<= MAX_READS`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DepthTargets {
    pub names: &'static [&'static str],
    pub sizes: [[u32; 2]; crate::gpu::MAX_READS],
    pub tiled: [bool; crate::gpu::MAX_READS],
}

impl DepthTargets {
    pub(crate) fn new(names: &'static [&'static str], targets: &[([u32; 2], bool)]) -> Self {
        assert!(
            names.len() <= crate::gpu::MAX_READS
                && names.len() == targets.len()
                && targets.iter().all(|(size, _)| !size.contains(&0)),
            "declare at most four depth targets, each of a positive size"
        );
        // Non-tiled targets precede tiled targets so suffix slices remain static.
        let mut seen_tiled = false;
        let mut sizes = [[0; 2]; crate::gpu::MAX_READS];
        let mut tiled = [false; crate::gpu::MAX_READS];
        for (i, &(size, is_tiled)) in targets.iter().enumerate() {
            assert!(
                !seen_tiled || is_tiled,
                "declare non-tiled depth targets before tiled depth targets"
            );
            seen_tiled |= is_tiled;
            sizes[i] = size;
            tiled[i] = is_tiled;
        }
        Self {
            names,
            sizes,
            tiled,
        }
    }
}

/// One tiled depth raster pass queued into a tiled depth target by [`Fitted::push_tile`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct DepthTile {
    pub target: usize,
    pub camera: [f32; 16],
    pub rect: [u32; 4],
}

/// A frame of a lit view, as [`crate::Producer::fit`] is given it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FrameAt {
    pub view: ViewId,
    /// The camera the view draws with at this frame: its pose and its lens
    /// between the last two ticks at the frame's phase.
    pub camera: exact_game_core::Camera,
    /// The view's size in pixels.
    pub pixels: [u32; 2],
    /// The presented tick whose preceding interval `phase` measures.
    pub tick: exact_game_core::Tick,
    pub phase: f32,
}

/// Where [`crate::Producer::fit`] writes cameras for non-tiled depth targets and
/// tiled passes for tiled depth targets it declared.
pub struct Fitted<'a> {
    pub(crate) cameras: &'a mut [Option<[f32; 16]>],
    pub(crate) tiles: &'a mut Vec<DepthTile>,
    pub(crate) names: &'static [&'static str],
    pub(crate) sizes: &'a [[u32; 2]],
    pub(crate) tiled: &'a [bool],
}

impl Fitted<'_> {
    /// Draws the non-tiled depth target declared `n`th from `matrix`: world to
    /// clip space, column by column, depth reversed (1 nearest).
    pub fn camera(&mut self, n: usize, matrix: [f32; 16]) {
        assert!(
            n < self.cameras.len() && !self.tiled[n],
            "depth target {n} is tiled or out of range: use push_tile for tiled targets"
        );
        self.cameras[n] = Some(matrix);
    }

    /// Queues one tiled depth raster pass into the tiled depth target declared `n`th,
    /// restricted to `rect` (`[x, y, width, height]` in target pixels).
    pub fn push_tile(&mut self, n: usize, matrix: [f32; 16], rect: [u32; 4]) {
        assert!(
            n < self.tiled.len() && self.tiled[n],
            "depth target {n} is not declared tiled"
        );
        assert!(
            self.tiles.len() < MAX_TILES,
            "at most {MAX_TILES} tiled depth passes may be fitted per frame"
        );
        validate_tile_rect(self.names[n], self.sizes[n], rect);
        self.tiles.push(DepthTile {
            target: n,
            camera: matrix,
            rect,
        });
    }
}
