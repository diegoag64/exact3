//! Canvas draw lists and sparse analytic coverage (LLP 1187 D5).
#![forbid(unsafe_code)]
mod blur;
mod clip;
mod destination;
mod gpu;
mod path;
mod raster;
mod resources;
mod shaders;
mod stroke;
pub use {
    blur::{BLUR_SAMPLES, blur_samples},
    clip::*,
    destination::{Budget, COPY_BUDGET, SCRATCH},
    gpu::*,
    path::*,
    raster::*,
    shaders::{DESTINATION_WGSL, PAINTER_WGSL, vertex_layout},
    stroke::stroke_within,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    NonZero,
    EvenOdd,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}
#[derive(Clone, Copy, Debug)]
pub struct StrokeStyle {
    pub width: f32,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter_limit: f32,
}
impl Default for StrokeStyle {
    fn default() -> Self {
        Self {
            width: 1.,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 10.,
        }
    }
}
/// Canvas 2D's operators. Those to `DestinationAtop` are fixed-function
/// blends; `Copy` and the four from `SourceIn` are unbounded: they replace
/// what the clip admits outside the shape with the transparent source. The
/// others change only pixels the shape covers; those from `Multiply` read
/// the destination's colour in the shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositeOp {
    SourceOver,
    DestinationOut,
    Copy,
    SourceAtop,
    DestinationOver,
    Lighter,
    Xor,
    Screen,
    SourceIn,
    SourceOut,
    DestinationIn,
    DestinationAtop,
    Multiply,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}
impl CompositeOp {
    /// Operators whose transparent source clears the destination.
    pub fn unbounded(self) -> bool {
        self == Self::Copy
            || (Self::SourceIn as u32..=Self::DestinationAtop as u32).contains(&(self as u32))
    }
}
#[derive(Clone, Debug)]
pub enum PainterCommand {
    Save,
    Restore,
    /// A device-space path, shared between draws, with its colour.
    Draw {
        path: std::sync::Arc<Path>,
        rule: FillRule,
        ink: Ink,
        op: CompositeOp,
    },
    Clip {
        path: Path,
        rule: FillRule,
        transform: Transform,
    },
    /// A device-space path's coverage blurred by a Gaussian of deviation
    /// `sigma` pixels, drawn `source-over`: a shadow.
    Blurred {
        path: std::sync::Arc<Path>,
        rule: FillRule,
        ink: Ink,
        sigma: f32,
    },
    Fill {
        path: Path,
        rule: FillRule,
        transform: Transform,
        color: Color,
        alpha: f32,
        op: CompositeOp,
    },
    Stroke {
        path: Path,
        style: StrokeStyle,
        transform: Transform,
        color: Color,
        alpha: f32,
        op: CompositeOp,
    },
}
#[derive(Clone, Debug, Default)]
pub struct PaintList(pub Vec<PainterCommand>);
impl PaintList {
    pub fn save(&mut self) {
        self.0.push(PainterCommand::Save)
    }
    pub fn restore(&mut self) {
        self.0.push(PainterCommand::Restore)
    }
    pub fn clip(&mut self, path: Path, rule: FillRule, transform: Transform) {
        self.0.push(PainterCommand::Clip {
            path,
            rule,
            transform,
        })
    }
}
