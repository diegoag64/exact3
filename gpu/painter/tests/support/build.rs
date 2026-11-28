//! The painter list's drawing builders for fixtures: each pushes one
//! `Fill`, `Stroke` or `Clip` command. Each includer uses only some.
#![allow(dead_code)]
use super::*;

pub trait Build {
    fn list(&mut self) -> &mut PaintList;
    fn fill(
        &mut self,
        path: Path,
        rule: FillRule,
        transform: Transform,
        color: Color,
        alpha: f32,
        op: CompositeOp,
    ) {
        self.list().0.push(PainterCommand::Fill {
            path,
            rule,
            transform,
            color,
            alpha,
            op,
        })
    }
    fn stroke(
        &mut self,
        path: Path,
        style: StrokeStyle,
        transform: Transform,
        color: Color,
        alpha: f32,
        op: CompositeOp,
    ) {
        self.list().0.push(PainterCommand::Stroke {
            path,
            style,
            transform,
            color,
            alpha,
            op,
        })
    }
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.fill(
            Path::rect(x, y, w, h),
            FillRule::NonZero,
            Transform::identity(),
            color,
            1.,
            CompositeOp::SourceOver,
        )
    }
    fn stroke_rect(&mut self, rect: [f32; 4], style: StrokeStyle, color: Color) {
        self.stroke_shape(Path::rect(rect[0], rect[1], rect[2], rect[3]), style, color)
    }
    fn fill_round_rect(&mut self, [x, y, w, h]: [f32; 4], radii: [f32; 4], color: Color) {
        self.fill(
            Path::round_rect(x, y, w, h, radii),
            FillRule::NonZero,
            Transform::identity(),
            color,
            1.,
            CompositeOp::SourceOver,
        )
    }
    fn stroke_round_rect(
        &mut self,
        [x, y, w, h]: [f32; 4],
        radii: [f32; 4],
        style: StrokeStyle,
        color: Color,
    ) {
        self.stroke_shape(Path::round_rect(x, y, w, h, radii), style, color)
    }
    fn stroke_shape(&mut self, path: Path, style: StrokeStyle, color: Color) {
        self.stroke(
            path,
            style,
            Transform::identity(),
            color,
            1.,
            CompositeOp::SourceOver,
        )
    }
    fn clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.list().clip(
            Path::rect(x, y, w, h),
            FillRule::NonZero,
            Transform::identity(),
        )
    }
}

impl Build for PaintList {
    fn list(&mut self) -> &mut PaintList {
        self
    }
}
