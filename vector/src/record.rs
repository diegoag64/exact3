//! The vector record: what a host needs to draw one `svg` subtree, computed
//! at build so that no host parses SVG (SVG 2 §8.2, §9.3, §10, §13).
//!
//! A record is bounded: at most 65,535 nodes, each a group or one shape, in
//! document order, every parent before its children.

use serde::Serialize;

/// One `svg` element's drawing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Record {
    /// `viewBox` as min-x, min-y, width, height; `None` draws user units as points.
    pub view_box: Option<[f32; 4]>,
    /// `preserveAspectRatio`'s alignment.
    pub align: Align,
    /// `preserveAspectRatio`'s `slice` (otherwise `meet`).
    pub slice: bool,
    /// The accessible name. `Some` is an image with that label; `None` is
    /// decorative and hidden from assistive technology.
    pub label: Option<String>,
    /// Groups and shapes in document order.
    pub nodes: Vec<Node>,
    /// The values the engine sets after build, each a row (see [`Row`]).
    pub rows: Vec<Row>,
}

/// `preserveAspectRatio`'s alignment: `none`, or x and y each min, mid or max.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Align {
    None,
    /// x then y, each 0 (min), 1 (mid) or 2 (max).
    Fit(u8, u8),
}

/// A group or a shape.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Node {
    /// Index of the enclosing group; `None` for a child of the `svg`.
    pub parent: Option<u16>,
    /// The node's own `transform` as `[a, b, c, d, e, f]`; ancestors' are theirs.
    pub transform: Option<[f32; 6]>,
    /// Group opacity, composited as one layer (SVG 2 §13.6, CSS Color 4 §15).
    pub opacity: f32,
    /// `None` for a group (`g`).
    pub shape: Option<Shape>,
}

/// A shape with its resolved paint: SVG's inherited paint properties are
/// resolved at build, so a host never cascades.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shape {
    pub geometry: Geometry,
    pub fill: Paint,
    pub fill_opacity: f32,
    pub even_odd: bool,
    pub stroke: Paint,
    pub stroke_opacity: f32,
    /// Stroke width in user units: the host's transform scales it once.
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    pub miter: f32,
    /// Dash lengths in user units, already repeated to an even count; empty is solid.
    pub dashes: Vec<f32>,
    pub dash_offset: f32,
}

/// What a shape draws, in its own user units.
///
/// Path data, points, `line`, `polyline` and `polygon` are segments. A
/// circle, an ellipse and a rect keep their compact forms: 4 and 6 numbers
/// against 26 and up to 34 as segments. Their outline, start point and
/// direction are SVG 2 §10's, rebuilt by [`Geometry::segments`] and by the host.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Geometry {
    Path(Vec<Seg>),
    Ellipse { cx: f32, cy: f32, rx: f32, ry: f32 },
    Rect { x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32 },
}

/// One absolute segment. Relative and shorthand commands, implicit repeats,
/// quadratics (elevated exactly) and arcs (as cubics of at most 90°) are
/// resolved by the build.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

/// A fill or stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Paint {
    None,
    /// `currentColor` where the subtree sets no `color`: the host's
    /// inherited text colour, which follows light and dark.
    Current,
    /// RGBA under a light and a dark scheme (equal when fixed).
    Color {
        light: u32,
        dark: u32,
    },
    /// A value the engine supplies: the index of a [`Row`].
    Row(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

/// A value bound to state: the engine evaluates the binding and the host
/// sets the layer's colour or opacity. Geometry is never a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Row {
    /// The plan node whose binding supplies the value.
    pub site: u32,
    pub what: Dynamic,
}

/// The properties that may change after build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Dynamic {
    Fill,
    Stroke,
    /// `color`, which every `currentColor` below it reads.
    Color,
}

const KAPPA: f32 = 0.552_284_8;

impl Geometry {
    /// The outline as segments, as SVG 2 §10 defines each shape's path.
    pub fn segments(&self) -> Vec<Seg> {
        use Seg::*;
        match *self {
            Geometry::Path(ref s) => s.clone(),
            Geometry::Ellipse { cx, cy, rx, ry } => {
                let (kx, ky) = (rx * KAPPA, ry * KAPPA);
                vec![
                    Move(cx + rx, cy),
                    Cubic(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry),
                    Cubic(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy),
                    Cubic(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry),
                    Cubic(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy),
                    Close,
                ]
            }
            Geometry::Rect { x, y, w, h, rx, ry } => {
                if rx <= 0.0 || ry <= 0.0 {
                    return vec![Move(x, y), Line(x + w, y), Line(x + w, y + h), Line(x, y + h), Close];
                }
                let (kx, ky, r, b) = (rx * KAPPA, ry * KAPPA, x + w, y + h);
                vec![
                    Move(x + rx, y),
                    Line(r - rx, y),
                    Cubic(r - rx + kx, y, r, y + ry - ky, r, y + ry),
                    Line(r, b - ry),
                    Cubic(r, b - ry + ky, r - rx + kx, b, r - rx, b),
                    Line(x + rx, b),
                    Cubic(x + rx - kx, b, x, b - ry + ky, x, b - ry),
                    Line(x, y + ry),
                    Cubic(x, y + ry - ky, x + rx - kx, y, x + rx, y),
                    Close,
                ]
            }
        }
    }
}

/// The binary form a host reads: little-endian, no padding.
///
/// ```text
/// record  := flags:u8 align:u8 nodes:u16 rows:u16 [viewBox:4f32] [label:u16 len, utf8]
///            node* row*
/// flags   := 1 viewBox | 2 slice | 4 label
/// align   := 0 none | 1 + x + 3y (x, y in 0..3)
/// node    := parent:u16 (0xffff none) kind:u8 (0 group 1 path 2 ellipse 3 rect)
///            bits:u8 [transform:6f32] [opacity:f32] shape?
/// bits    := 1 transform | 2 opacity | 4 even-odd | 8 stroke | 16 dashes
///            | 32 fill-opacity | 64 stroke-opacity
/// shape   := paint(fill) [fill-opacity:f32] [paint(stroke) width:f32 cap:u8 join:u8
///            miter:f32 [count:u8 dash:f32* offset:f32] [stroke-opacity:f32]] geometry
/// paint   := 0 none | 1 current | 2 rgba:u32 | 3 light:u32 dark:u32 | 4 row:u16
/// path    := count:u16 verb:u8* point:2f32* (verbs 0 move 1 line 2 cubic 3 close)
/// ellipse := 4f32; rect := 6f32
/// row     := site:u32 what:u8 (0 fill 1 stroke 2 color)
/// ```
pub fn encode(r: &Record) -> Vec<u8> {
    try_encode(r).expect("vector record exceeds binary wire limits")
}

/// Checked binary encoding; refuses any record that exceeds the wire format's integer limits.
pub fn try_encode(r: &Record) -> Result<Vec<u8>, String> {
    let node_count = u16::try_from(r.nodes.len()).map_err(|_| {
        format!("record has {} nodes (limit {}); simplify the svg to at most 65,535 nodes", r.nodes.len(), u16::MAX)
    })?;
    let row_count = u16::try_from(r.rows.len()).map_err(|_| {
        format!(
            "record has {} dynamic paint rows (limit {}); reduce state-bound paints to at most 65,535",
            r.rows.len(),
            u16::MAX
        )
    })?;
    let mut o = Vec::new();
    let flags = r.view_box.is_some() as u8 | (r.slice as u8) << 1 | (r.label.is_some() as u8) << 2;
    o.push(flags);
    o.push(match r.align {
        Align::None => 0,
        Align::Fit(x, y) => 1 + x + 3 * y,
    });
    o.extend(node_count.to_le_bytes());
    o.extend(row_count.to_le_bytes());
    let f = |o: &mut Vec<u8>, v: f32| o.extend(v.to_le_bytes());
    if let Some(vb) = r.view_box {
        vb.iter().for_each(|v| f(&mut o, *v));
    }
    if let Some(label) = &r.label {
        let len = u16::try_from(label.len()).map_err(|_| {
            format!(
                "accessible label is {} bytes (limit {}); shorten the svg aria-label to at most 65,535 UTF-8 bytes",
                label.len(),
                u16::MAX
            )
        })?;
        o.extend(len.to_le_bytes());
        o.extend(label.as_bytes());
    }
    for n in &r.nodes {
        if n.parent == Some(u16::MAX) {
            return Err(
                "node parent 0xffff collides with the root sentinel; simplify the svg to at most 65,535 nodes".into()
            );
        }
        o.extend(n.parent.unwrap_or(u16::MAX).to_le_bytes());
        let s = n.shape.as_ref();
        o.push(match s.map(|s| &s.geometry) {
            None => 0,
            Some(Geometry::Path(_)) => 1,
            Some(Geometry::Ellipse { .. }) => 2,
            Some(Geometry::Rect { .. }) => 3,
        });
        let stroke = s.is_some_and(|s| s.stroke != Paint::None);
        let bits = n.transform.is_some() as u8
            | ((n.opacity != 1.0) as u8) << 1
            | (s.is_some_and(|s| s.even_odd) as u8) << 2
            | (stroke as u8) << 3
            | ((stroke && s.is_some_and(|s| !s.dashes.is_empty())) as u8) << 4
            | (s.is_some_and(|s| s.fill_opacity != 1.0) as u8) << 5
            | ((stroke && s.is_some_and(|s| s.stroke_opacity != 1.0)) as u8) << 6;
        o.push(bits);
        if let Some(t) = n.transform {
            t.iter().for_each(|v| f(&mut o, *v));
        }
        if n.opacity != 1.0 {
            f(&mut o, n.opacity);
        }
        let Some(s) = s else { continue };
        paint(&mut o, s.fill);
        if s.fill_opacity != 1.0 {
            f(&mut o, s.fill_opacity);
        }
        if stroke {
            paint(&mut o, s.stroke);
            f(&mut o, s.width);
            o.push(s.cap as u8);
            o.push(s.join as u8);
            f(&mut o, s.miter);
            if !s.dashes.is_empty() {
                let dash_count = u8::try_from(s.dashes.len()).map_err(|_| {
                    format!(
                        "stroke-dasharray has {} entries (limit {}); shorten the dash list to at most 255 entries",
                        s.dashes.len(),
                        u8::MAX
                    )
                })?;
                o.push(dash_count);
                s.dashes.iter().for_each(|v| f(&mut o, *v));
                f(&mut o, s.dash_offset);
            }
            if s.stroke_opacity != 1.0 {
                f(&mut o, s.stroke_opacity);
            }
        }
        match &s.geometry {
            Geometry::Path(segs) => {
                let seg_count = u16::try_from(segs.len()).map_err(|_| {
                    format!(
                        "path has {} segments (limit {}); simplify or split the path to at most 65,535 segments",
                        segs.len(),
                        u16::MAX
                    )
                })?;
                o.extend(seg_count.to_le_bytes());
                for seg in segs {
                    o.push(match seg {
                        Seg::Move(..) => 0,
                        Seg::Line(..) => 1,
                        Seg::Cubic(..) => 2,
                        Seg::Close => 3,
                    });
                }
                for seg in segs {
                    match *seg {
                        Seg::Move(x, y) | Seg::Line(x, y) => [x, y].iter().for_each(|v| f(&mut o, *v)),
                        Seg::Cubic(a, b, c, d, e, g) => [a, b, c, d, e, g].iter().for_each(|v| f(&mut o, *v)),
                        Seg::Close => {}
                    }
                }
            }
            Geometry::Ellipse { cx, cy, rx, ry } => [cx, cy, rx, ry].iter().for_each(|v| f(&mut o, **v)),
            Geometry::Rect { x, y, w, h, rx, ry } => [x, y, w, h, rx, ry].iter().for_each(|v| f(&mut o, **v)),
        }
    }
    for row in &r.rows {
        o.extend(row.site.to_le_bytes());
        o.push(row.what as u8);
    }
    Ok(o)
}

fn paint(o: &mut Vec<u8>, p: Paint) {
    match p {
        Paint::None => o.push(0),
        Paint::Current => o.push(1),
        Paint::Color { light, dark } if light == dark => {
            o.push(2);
            o.extend(light.to_le_bytes());
        }
        Paint::Color { light, dark } => {
            o.push(3);
            o.extend(light.to_le_bytes());
            o.extend(dark.to_le_bytes());
        }
        Paint::Row(i) => {
            o.push(4);
            o.extend(i.to_le_bytes());
        }
    }
}
