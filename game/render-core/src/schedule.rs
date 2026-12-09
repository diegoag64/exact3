//! Pass schedules: cameras, targets, tiles, and pass builders (`LLP 1232.004`).

use crate::producer::{Pass, Role};
use exact_gpu_device::Format;

/// The camera a pass is drawn from.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum PassCamera {
    /// The view's, between its last two ticks at the frame's phase.
    View,
    /// A matrix the schedule gives: world to clip space, column by column, with
    /// depth reversed ([`crate::ViewMath::matrix`] of a camera is one).
    Matrix([f32; 16]),
    /// Logical-point screen space: `(0, 0)` at top-left,
    /// `(pixels.x / scale, pixels.y / scale)` at bottom-right.
    Screen,
}

impl PassCamera {
    pub(crate) fn resolve<'a>(
        &'a self,
        view: &'a [f32; 16],
        screen: &'a [f32; 16],
    ) -> &'a [f32; 16] {
        match self {
            Self::View => view,
            Self::Matrix(matrix) => matrix,
            Self::Screen => screen,
        }
    }
}

/// Logical-point orthographic projection `(0, 0)` top-left to `(logical_w, logical_h)`
/// bottom-right, with reversed clip depth inside `(0, 1)`.
pub(crate) fn screen_matrix(pixels: [u32; 2], scale: f32) -> [f32; 16] {
    if !(scale > 0.0 && scale.is_finite()) || pixels[0] == 0 || pixels[1] == 0 {
        crate::refusal::view_empty(pixels[0], pixels[1]);
    }
    let logical_w = pixels[0] as f32 / scale;
    let logical_h = pixels[1] as f32 / scale;
    if !(logical_w > 0.0 && logical_w.is_finite() && logical_h > 0.0 && logical_h.is_finite()) {
        crate::refusal::view_empty(pixels[0], pixels[1]);
    }
    let sx = 2.0 / logical_w;
    let sy = -2.0 / logical_h;
    let sz = 0.5 / crate::ORTHOGRAPHIC_DEPTH;
    [
        sx, 0.0, 0.0, 0.0, 0.0, sy, 0.0, 0.0, 0.0, 0.0, sz, 0.0, -1.0, 1.0, 0.0001, 1.0,
    ]
}

/// What a pass draws into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PassTarget {
    /// The view's target, and the depth texture of its size.
    View,
    /// A depth texture the schedule names, of a size in pixels. The renderer
    /// makes it; a later pass may read it.
    Depth(&'static str, [u32; 2]),
    /// A colour texture the schedule names, in the renderer's encoded target
    /// format and a size in pixels, with its own depth texture. A later pass
    /// may read the colour.
    Color(&'static str, [u32; 2]),
    /// A colour texture of [`crate::LINEAR_FORMAT`], otherwise as `Color`: it
    /// carries linear light from one pass to the next, drawn by pipelines made
    /// with [`crate::Pipeline::linear`].
    Linear(&'static str, [u32; 2]),
}

impl PassTarget {
    pub(crate) fn extent(self, pixels: [u32; 2]) -> [u32; 2] {
        match self {
            Self::View => pixels,
            Self::Depth(_, size) | Self::Color(_, size) | Self::Linear(_, size) => size,
        }
    }

    pub(crate) fn color_format(self, encoded: Format) -> Format {
        match self {
            Self::Linear(..) => crate::LINEAR_FORMAT,
            _ => encoded,
        }
    }
}

/// The ordinary tag is one. Higher tags select registered pipelines, leaving the
/// effect ordinal intact, including the automatic effect at the end of a chain.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub(crate) struct PostDraw {
    pipeline: std::num::NonZeroU32,
    ordinal: u32,
}

/// Validates a tile `[x, y, width, height]` against `extent` without arithmetic overflow.
pub(crate) fn validate_tile_rect(name: &str, extent: [u32; 2], rect: [u32; 4]) {
    let [x, y, w, h] = rect;
    assert!(
        w > 0
            && h > 0
            && x <= extent[0]
            && w <= extent[0] - x
            && y <= extent[1]
            && h <= extent[1] - y,
        "pass `{name}` tile [{x}, {y}, {w}, {h}] is outside target extent {extent:?}"
    );
}

/// One pass of a schedule. It is made by [`ScheduledPass::color`] or
/// [`ScheduledPass::depth_only`] and their methods, so it can gain a field:
///
/// ```compile_fail,E0639
/// use exact_game_render_core::*;
///
/// let pass = ScheduledPass { clear_depth: false, ..ScheduledPass::color() };
/// ```
///
/// ```no_run
/// use exact_game_render_core::*;
///
/// let pass = ScheduledPass::color().clear(None, false).reads(&["shade"]);
/// assert_eq!((pass.name, pass.clear_depth, pass.reads), ("color", false, &["shade"][..]));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ScheduledPass {
    /// What producers know the pass by: one that named its passes
    /// ([`crate::Registrar::passes`]) is drawn in those of the names it gave.
    pub name: &'static str,
    pub role: Role,
    pub camera: PassCamera,
    pub target: PassTarget,
    /// The colour the pass clears its target to before it draws; `None` keeps
    /// what is there.
    pub clear_color: Option<[f32; 4]>,
    /// Whether the pass clears depth before it draws, or keeps what the pass
    /// before it into the same target wrote. Depth does not outlive a frame: the
    /// first pass of a frame into a target draws over a cleared depth either way.
    /// The clear depth is fixed at zero. Scheduled passes have no stencil attachment.
    pub clear_depth: bool,
    pub(crate) color_only: bool,
    /// The textures of earlier passes it samples, by name: at most
    /// [`crate::MAX_READS`]. Its uniforms carry the matrix each was drawn through,
    /// in this order.
    pub reads: &'static [&'static str],
    pub(crate) post: Option<PostDraw>,
    /// An earlier target whose depth this pass loads and preserves.
    pub depth_from: Option<PassTarget>,
    /// Draws encoded producers after the chain, excluding producers whose
    /// linear variant already drew the scene.
    pub encoded_only: bool,
    /// Optional sub-rectangle `[x, y, width, height]` in target pixels for viewport and scissor.
    pub tile: Option<[u32; 4]>,
    /// When true, skips all producer draw collection so the pass executes only its attachment clear.
    pub clear_only: bool,
}

impl ScheduledPass {
    /// A colour pass named `color`, from the view's camera into the view's
    /// target, over black and a cleared depth buffer.
    pub const fn color() -> ScheduledPass {
        ScheduledPass {
            name: "color",
            role: Role::Color,
            camera: PassCamera::View,
            target: PassTarget::View,
            clear_color: Some([0.0, 0.0, 0.0, 1.0]),
            clear_depth: true,
            color_only: false,
            reads: &[],
            post: None,
            depth_from: None,
            encoded_only: false,
            tile: None,
            clear_only: false,
        }
    }

    /// A pass named `depth` that writes depth alone, from the view's camera into
    /// the view's depth buffer, cleared.
    pub const fn depth_only() -> ScheduledPass {
        ScheduledPass {
            name: "depth",
            role: Role::DepthOnly,
            clear_color: None,
            ..ScheduledPass::color()
        }
    }

    /// Gives the pass the name producers register for participation.
    pub const fn named(mut self, name: &'static str) -> ScheduledPass {
        self.name = name;
        self
    }

    pub const fn camera(mut self, matrix: [f32; 16]) -> ScheduledPass {
        self.camera = PassCamera::Matrix(matrix);
        self
    }

    /// Draws in logical-point screen space: `(0, 0)` top-left to `(logical_w, logical_h)` bottom-right.
    pub const fn screen(mut self) -> ScheduledPass {
        self.camera = PassCamera::Screen;
        self
    }

    pub const fn target(mut self, target: PassTarget) -> ScheduledPass {
        self.target = target;
        self
    }

    /// Draws into a named colour target without allocating or binding depth.
    pub const fn color_only(mut self) -> Self {
        self.color_only = true;
        self
    }

    /// Uses the depth attachment of an earlier target of the same size.
    pub const fn depth_from(mut self, target: PassTarget) -> Self {
        self.depth_from = Some(target);
        self.clear_depth = false;
        self
    }

    /// Draws the encoded producers left after the linear scene and its effects.
    pub const fn encoded_only(mut self) -> Self {
        self.encoded_only = true;
        self
    }

    /// Restricts rasterization to `[x, y, width, height]` in target pixels via viewport and scissor.
    pub const fn tile(mut self, rect: [u32; 4]) -> Self {
        self.tile = Some(rect);
        self
    }

    /// Skips all producer draw collection so the pass executes only its attachment clear.
    pub const fn clear_only(mut self) -> Self {
        self.clear_only = true;
        self
    }

    pub const fn clear(mut self, color: Option<[f32; 4]>, depth: bool) -> ScheduledPass {
        (self.clear_color, self.clear_depth) = (color, depth);
        self
    }

    pub const fn reads(mut self, reads: &'static [&'static str]) -> ScheduledPass {
        self.reads = reads;
        self
    }

    /// Selects the registered pipeline of a step of this effect.
    pub const fn step(mut self, pipeline: crate::PipelineId) -> Self {
        let draw = self
            .post
            .as_mut()
            .expect("select an effect before its step");
        let tag = pipeline
            .0
            .checked_add(2)
            .expect("a step pipeline fits its tag");
        draw.pipeline = std::num::NonZeroU32::new(tag).unwrap();
        self
    }

    /// The effect declaration this pass draws.
    pub fn effect_ordinal(&self) -> Option<u32> {
        self.post.map(|draw| draw.ordinal)
    }

    /// Makes this the full-screen pass for one effect declaration ordinal.
    #[doc(hidden)]
    pub const fn effect(mut self, ordinal: u32) -> ScheduledPass {
        self.post = Some(PostDraw {
            ordinal,
            pipeline: std::num::NonZeroU32::MIN,
        });
        self
    }
}

impl Pass<'_> {
    /// The pipeline selected by a multi-pass effect's cached schedule.
    pub fn step(&self) -> Option<crate::PipelineId> {
        self.pass
            .post?
            .pipeline
            .get()
            .checked_sub(2)
            .map(crate::PipelineId)
    }
}

/// The schedule [`crate::Renderer::frame`] runs: one colour pass over a cleared, reversed
/// depth buffer.
pub const SCHEDULE: [ScheduledPass; 1] = [ScheduledPass::color()];
