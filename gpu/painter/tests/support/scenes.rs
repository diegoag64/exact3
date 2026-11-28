use exact_gpu_painter::*;
#[path = "build.rs"]
mod build;
pub use build::Build;
const BLUE: Color = Color {
    r: 32,
    g: 95,
    b: 221,
    a: 255,
};
const ORANGE: Color = Color {
    r: 244,
    g: 130,
    b: 12,
    a: 230,
};
fn star() -> Path {
    let mut p = Path::new();
    p.move_to(30., 3.)
        .line_to(48., 53.)
        .line_to(4., 22.)
        .line_to(57., 20.)
        .line_to(13., 52.)
        .close();
    p
}
pub fn scenes() -> Vec<(&'static str, PaintList)> {
    let id = Transform::identity();
    let over = CompositeOp::SourceOver;
    let mut out = vec![];
    let mut p = PaintList::default();
    p.fill_rect(3., 4., 20., 27., BLUE);
    p.stroke_rect(
        [29., 7., 28., 23.],
        StrokeStyle {
            width: 4.,
            ..Default::default()
        },
        ORANGE,
    );
    p.fill_round_rect([3., 34., 24., 27.], [7., 3., 9., 6.], ORANGE);
    p.stroke_round_rect(
        [34., 37., 21., 20.],
        [5.; 4],
        StrokeStyle {
            width: 3.,
            ..Default::default()
        },
        BLUE,
    );
    out.push(("rectangles", p));
    for (name, rule) in [
        ("winding", FillRule::NonZero),
        ("even-odd", FillRule::EvenOdd),
    ] {
        let mut p = PaintList::default();
        p.fill(star(), rule, id, ORANGE, 1., over);
        p.fill(Path::rect(16., 14., 25., 33.), rule, id, BLUE, 0.56, over);
        out.push((name, p))
    }
    for (name, cap, join) in [
        ("butt-miter", LineCap::Butt, LineJoin::Miter),
        ("round", LineCap::Round, LineJoin::Round),
        ("square-bevel", LineCap::Square, LineJoin::Bevel),
    ] {
        let mut p = PaintList::default();
        let mut path = Path::new();
        path.move_to(3., 50.).line_to(10., 16.).line_to(16., 90.);
        p.stroke(
            path,
            StrokeStyle {
                width: 4.,
                cap,
                join,
                miter_limit: 4.,
            },
            Transform::scale(3., 0.5),
            BLUE,
            1.,
            over,
        );
        out.push((name, p))
    }
    let mut p = PaintList::default();
    p.save();
    p.clip_rect(7., 11., 45., 39.);
    p.clip(star(), FillRule::EvenOdd, id);
    p.fill_rect(0., 0., 64., 64., BLUE);
    p.restore();
    p.fill_rect(1., 1., 8., 13., ORANGE);
    out.push(("restored", p));
    for (name, op, empty, clipped) in [
        ("dest-out", CompositeOp::DestinationOut, false, true),
        ("copy", CompositeOp::Copy, false, false),
        ("empty-copy", CompositeOp::Copy, true, false),
        ("clipped-copy", CompositeOp::Copy, false, true),
        ("empty-clipped-copy", CompositeOp::Copy, true, true),
    ] {
        let mut p = PaintList::default();
        p.fill_rect(0., 0., 64., 64., BLUE);
        if clipped {
            p.clip_rect(12.5, 5.25, 32., 44.5);
            p.clip(star(), FillRule::NonZero, id)
        }
        let path = if empty {
            Path::new()
        } else {
            Path::rect(9.5, 2., 26., 38.5)
        };
        p.fill(path, FillRule::NonZero, id, ORANGE, 0.75, op);
        out.push((name, p))
    }
    let mut p = PaintList::default();
    p.fill_rect(0., 0., 64., 64., BLUE);
    let shape = star();
    p.clip(shape.clone(), FillRule::EvenOdd, id);
    p.fill(shape, FillRule::EvenOdd, id, ORANGE, 1., over);
    out.push(("coincident-edges", p));
    // Each further blend: a translucent star over a translucent ground.
    for (name, op) in [
        ("source-atop", CompositeOp::SourceAtop),
        ("destination-over", CompositeOp::DestinationOver),
        ("lighter", CompositeOp::Lighter),
        ("xor", CompositeOp::Xor),
        ("screen", CompositeOp::Screen),
        ("source-in", CompositeOp::SourceIn),
        ("source-out", CompositeOp::SourceOut),
        ("destination-in", CompositeOp::DestinationIn),
        ("destination-atop", CompositeOp::DestinationAtop),
        ("multiply", CompositeOp::Multiply),
        ("overlay", CompositeOp::Overlay),
        ("darken", CompositeOp::Darken),
        ("lighten", CompositeOp::Lighten),
        ("color-dodge", CompositeOp::ColorDodge),
        ("color-burn", CompositeOp::ColorBurn),
        ("hard-light", CompositeOp::HardLight),
        ("soft-light", CompositeOp::SoftLight),
        ("difference", CompositeOp::Difference),
        ("exclusion", CompositeOp::Exclusion),
        ("hue", CompositeOp::Hue),
        ("saturation", CompositeOp::Saturation),
        ("color", CompositeOp::Color),
        ("luminosity", CompositeOp::Luminosity),
    ] {
        let mut p = PaintList::default();
        p.fill(
            Path::rect(2., 3., 44., 46.),
            FillRule::NonZero,
            id,
            BLUE,
            0.6,
            over,
        );
        p.fill(star(), FillRule::NonZero, id, ORANGE, 0.7, op);
        out.push((name, p))
    }
    // The floored source-over's two blends, over a translucent ground.
    let mut p = PaintList::default();
    p.fill(
        Path::rect(2., 3., 44., 46.),
        FillRule::NonZero,
        id,
        BLUE,
        0.6,
        over,
    );
    p.0.push(PainterCommand::Draw {
        path: std::sync::Arc::new(star()),
        rule: FillRule::NonZero,
        ink: Ink::Floored([60, 32, 3, 80]),
        op: over,
    });
    out.push(("floored-source-over", p));
    // An unbounded operator under a clip with fractional edges: the copy,
    // the clip's erase and the shape's addition over the destination as it was.
    let mut p = PaintList::default();
    p.fill(
        Path::rect(2., 3., 44., 46.),
        FillRule::NonZero,
        id,
        BLUE,
        0.6,
        over,
    );
    p.clip_rect(10.25, 9.5, 40.5, 41.25);
    p.fill(
        star(),
        FillRule::NonZero,
        id,
        ORANGE,
        0.7,
        CompositeOp::SourceIn,
    );
    out.push(("source-in-under-a-fractional-clip", p));
    out
}

/// The scenes a painter made without the destination module draws: none
/// has an operator that reads the destination, nor an unbounded one under
/// a clip.
#[allow(dead_code)]
pub fn base() -> Vec<(&'static str, PaintList)> {
    let reads = |list: &PaintList| {
        let clipped = list
            .0
            .iter()
            .any(|c| matches!(c, PainterCommand::Clip { .. }));
        list.0.iter().any(|c| match c {
            PainterCommand::Fill { op, .. }
            | PainterCommand::Stroke { op, .. }
            | PainterCommand::Draw { op, .. } => {
                op.reads_destination() || (clipped && op.unbounded() && *op != CompositeOp::Copy)
            }
            _ => false,
        })
    };
    scenes()
        .into_iter()
        .filter(|(_, list)| !reads(list))
        .collect()
}
