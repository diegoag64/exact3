//! 2D sprites, signed-distance shapes, and numeric counters (LLP 1183 D7;
//! LLP 1183.000 C1).
//!
//! A game registers looks and adds `Sprites::new(atlas)`, optionally followed by
//! `.shapes()` and `.numbers()`. Owner poses come from the render core.
//!
//! # Draw order
//! Blend class (opaque, alpha, additive), ascending layer, mode (Y before Key),
//! then the full order value: descending finite world y or ascending i32 key.
//! The core breaks ties by entity index or instance scope and canonical key,
//! then part: sprite 0, shape interior 1 and rim 2, glyph columns from the right
//! starting at 3. Opaque interiors write depth; their rims draw in the alpha
//! class at the same layer and order, without depth writes.
//!
//! # Built-in digit font
//!
//! [`Number`] draws from a 5x7 pixel bitmap font covering `0`..=`9`, `-`, `.`,
//! `:`, and `%`, packed into a 70x7 RGBA atlas (1,960 bytes) generated when the
//! producer registers. Each glyph is one record; changing a number's value
//! rewrites only the glyphs that changed.
#![forbid(unsafe_code)]

mod font;
pub mod refusal;
mod shader;
mod sort;

pub use font::{glyph_bitmap, FONT_ATLAS_SIZE, GLYPH_SIZE};

use exact_game_core::data::OrderedMap;
#[cfg(debug_assertions)]
use exact_game_core::data::OrderedSet;
use exact_game_core::math::{sqrt, Vec2, Vec3};
use exact_game_core::{components, Owner};
use exact_game_render_core::{
    Batch, Blend as CoreBlend, Changes, Draw, Filter, GeometryId, Pass, PayloadId, Pipeline,
    PipelineId, Placed, Producer, Records, Registrar, Reported, Role, Seen, VertexFormat, ViewMath,
};

macro_rules! setters {
    ($ty:ident, $($field:ident : $fty:ty),* $(,)?) => {
        impl $ty {
            $(pub fn $field(mut self, $field: $fty) -> $ty { self.$field = $field; self })*
        }
    };
}

/// How two records on the same layer are ordered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Order {
    /// Ordered by the owner's world `y` at the tick: lower on screen draws later.
    Y,
    /// Ordered by an explicit key: higher keys draw later.
    Key(i32),
}

impl Default for Order {
    fn default() -> Order {
        Order::Key(0)
    }
}

/// How a sprite or shape joins what the target already holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Blend {
    /// Replaces what is behind it and writes depth.
    #[default]
    Opaque,
    /// Covers what is behind it by alpha, drawn after opaque records without writing depth.
    Alpha,
    /// Adds source colour times its alpha; destination alpha stays unchanged.
    Add,
}

/// Which rectangle of the atlas a [`Sprite`] shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Region {
    /// A cell of the atlas's uniform grid, counted along rows from the top left.
    Cell(u16),
    /// A sub-rectangle in atlas pixels from the top left.
    Rect {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
}

/// A textured quad drawn at its owner's pose.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Sprite {
    pub region: Region,
    pub size: Vec2,
    pub tint: [u8; 4],
    pub layer: i16,
    pub order: Order,
    pub blend: Blend,
    /// Point in the unit square placed at the pose: `(0.5, 0.5)` centre, `(0, 0)` bottom-left.
    pub pivot: Vec2,
    /// Mirrors texels horizontally (`flip[0]`) and vertically (`flip[1]`).
    pub flip: [bool; 2],
}

impl Sprite {
    /// An opaque, centered, unflipped sprite showing atlas grid `cell`.
    pub fn cell(cell: u16, size: Vec2) -> Sprite {
        Sprite {
            region: Region::Cell(cell),
            size,
            tint: [255; 4],
            layer: 0,
            order: Order::Key(0),
            blend: Blend::Opaque,
            pivot: Vec2::new(0.5, 0.5),
            flip: [false, false],
        }
    }

    /// An opaque, centered, unflipped sprite showing a pixel sub-rectangle.
    pub fn rect(x: u32, y: u32, width: u32, height: u32, size: Vec2) -> Sprite {
        Sprite {
            region: Region::Rect {
                x,
                y,
                width,
                height,
            },
            ..Sprite::cell(0, size)
        }
    }
}
setters!(Sprite, region: Region, size: Vec2, tint: [u8; 4], layer: i16, order: Order, blend: Blend, pivot: Vec2, flip: [bool; 2]);

/// An optional outer outline on a [`Shape`], extending outward from the fill edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    pub width: f32,
    pub colour: [u8; 4],
}

/// The geometry of a [`Shape`] look.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum ShapeKind {
    Circle {
        radius: f32,
    },
    Ring {
        radius: f32,
        width: f32,
    },
    /// Counter-clockwise arc in radians, wrapping across zero. Equal angles are
    /// empty; a positive difference of at least one full turn is a ring.
    Arc {
        radius: f32,
        width: f32,
        from: f32,
        to: f32,
    },
    Box {
        half: Vec2,
        corner: f32,
    },
    /// Butt-capped segment from the pose to `to`, with full thickness `width`.
    /// A zero-length segment is a circular dot of that diameter.
    Line {
        to: Vec2,
        width: f32,
    },
    /// Round-capped segment from `(0, 0)` to `to` with radius `radius`.
    Capsule {
        to: Vec2,
        radius: f32,
    },
}

/// A signed-distance shape drawn without a texture, antialiased over one pixel.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Shape {
    pub kind: ShapeKind,
    pub fill: [u8; 4],
    pub outline: Option<Outline>,
    pub layer: i16,
    pub order: Order,
    pub blend: Blend,
}

impl Shape {
    pub fn new(kind: ShapeKind, fill: [u8; 4]) -> Shape {
        Shape {
            kind,
            fill,
            outline: None,
            layer: 0,
            order: Order::Key(0),
            blend: Blend::Opaque,
        }
    }
    pub fn circle(radius: f32, fill: [u8; 4]) -> Shape {
        Shape::new(ShapeKind::Circle { radius }, fill)
    }
    pub fn ring(radius: f32, width: f32, fill: [u8; 4]) -> Shape {
        Shape::new(ShapeKind::Ring { radius, width }, fill)
    }
    pub fn arc(radius: f32, width: f32, from: f32, to: f32, fill: [u8; 4]) -> Shape {
        Shape::new(
            ShapeKind::Arc {
                radius,
                width,
                from,
                to,
            },
            fill,
        )
    }
    pub fn rounded_box(half: Vec2, corner: f32, fill: [u8; 4]) -> Shape {
        Shape::new(ShapeKind::Box { half, corner }, fill)
    }
    pub fn line(to: Vec2, width: f32, fill: [u8; 4]) -> Shape {
        Shape::new(ShapeKind::Line { to, width }, fill)
    }
    pub fn capsule(to: Vec2, radius: f32, fill: [u8; 4]) -> Shape {
        Shape::new(ShapeKind::Capsule { to, radius }, fill)
    }
    pub fn outline(mut self, width: f32, colour: [u8; 4]) -> Shape {
        self.outline = Some(Outline { width, colour });
        self
    }
}
setters!(Shape, kind: ShapeKind, fill: [u8; 4], layer: i16, order: Order, blend: Blend);

/// A counter anchored at its right edge, drawn from the built-in 5x7 font.
/// Glyphs are stable columns from the right; space padding emits no records.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Number {
    pub value: i64,
    pub digits: u8,
    pub zero_pad: bool,
    /// The value is in units of ten to minus this many decimal places.
    pub decimals: u8,
    pub percent: bool,
    /// Displays minutes and seconds; the value is seconds, with `decimals` precision.
    pub minutes_seconds: bool,
    pub blend: Blend,
    pub size: f32,
    pub colour: [u8; 4],
    pub layer: i16,
    pub order: Order,
}

impl Number {
    pub fn new(value: i64, size: f32, colour: [u8; 4]) -> Number {
        Number {
            value,
            digits: 0,
            zero_pad: false,
            decimals: 0,
            percent: false,
            minutes_seconds: false,
            blend: Blend::Alpha,
            size,
            colour,
            layer: 0,
            order: Order::Key(0),
        }
    }
}
setters!(Number, value: i64, size: f32, colour: [u8; 4], digits: u8, zero_pad: bool, decimals: u8, percent: bool, minutes_seconds: bool, blend: Blend, layer: i16, order: Order);

components! { looks: [Sprite, Shape, Number], }

/// What kind of 2D primitive a [`Seen`] record drew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DrawnKind {
    Sprite,
    Circle,
    Ring,
    Arc,
    Box,
    Line,
    Capsule,
    Glyph(char),
}

/// Decoded look-report metadata for a record drawn by [`Sprites`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Reported2d {
    pub rect: [f32; 4],
    pub depth: f32,
    pub layer: i16,
    pub order: Order,
    pub blend: Blend,
    pub kind: DrawnKind,
    pub colour: [u8; 4],
}

const KIND_SPRITE: u32 = 0;
const KIND_DIGIT: u32 = 1;
const KIND_CIRCLE: u32 = 2;
const KIND_RING: u32 = 3;
const KIND_ARC: u32 = 4;
const KIND_BOX: u32 = 5;
const KIND_LINE: u32 = 6;
const KIND_CAPSULE: u32 = 7;
const KIND_CIRCLE_AS_BOX: u32 = 8;
const FLAG_ORDER_Y: u32 = 1 << 6;
const PART_SPRITE: u32 = 0;
const PART_SHAPE: u32 = 1;
const PART_RIM: u32 = 2;
const PART_NUMBER_BASE: u32 = 3;
const FLAG_RIM: u32 = 1 << 7;

/// Decodes a [`Seen`] entry produced by [`Sprites`] into its 2D kind, layer,
/// order, blend, screen bounds and colour. Returns `None` for other producers.
pub fn describe(seen: &Seen) -> Option<Reported2d> {
    if seen.producer != "sprites" {
        return None;
    }
    let meta = seen.record.words[1];
    let kind = match meta & 0xF {
        KIND_SPRITE => DrawnKind::Sprite,
        KIND_DIGIT => DrawnKind::Glyph(font::glyph_char(((meta >> 8) & 0xFF) as u8)?),
        KIND_CIRCLE | KIND_CIRCLE_AS_BOX => DrawnKind::Circle,
        KIND_RING => DrawnKind::Ring,
        KIND_ARC => DrawnKind::Arc,
        KIND_BOX => DrawnKind::Box,
        KIND_LINE => DrawnKind::Line,
        KIND_CAPSULE => DrawnKind::Capsule,
        _ => return None,
    };
    let blend = [Blend::Opaque, Blend::Alpha, Blend::Add][(((meta >> 4) & 0x3) as usize).min(2)];
    Some(Reported2d {
        rect: seen.placed.rect,
        depth: seen.placed.depth,
        layer: (meta >> 16) as u16 as i16,
        order: sort::decode_order(seen.record.sort),
        blend,
        kind,
        colour: seen.placed.tint,
    })
}

/// A behaviour broken on purpose, for an acceptance check to refuse.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault2d {
    OrderByEntityIndex,
    FullResort,
    OwnerPoseNotifications,
    BlendedEntityOrder,
    IgnoreFlipPivotRegion,
    CircleAsBox,
    RewriteAllGlyphs,
    OneDrawPerRecord,
    AddressInPayload,
    GlyphsFromLeft,
    NarrowEdge,
    RimWritesDepth,
    UnwrappedArc,
    IgnoreFormats,
    AlwaysKinds,
    TruncatedOrder,
    AddAsOpaque,
    AddAlphaChanges,
    SkipRefusals,
    RadialCaps,
}

/// A texture a game provides as RGBA bytes, optionally cut into a uniform grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Atlas {
    size: [u32; 2],
    grid: [u32; 2],
    rgba: Vec<u8>,
}

impl Atlas {
    /// An atlas of `size` pixels, `grid` cells across and down, from RGBA bytes.
    ///
    /// # Panics
    /// When the bytes are not `size`'s pixels, or `grid` does not divide `size`.
    pub fn new(size: [u32; 2], grid: [u32; 2], rgba: Vec<u8>) -> Atlas {
        let [w, h] = size;
        let pixels = w as usize * h as usize;
        if !(pixels > 0 && rgba.len() == pixels * 4) {
            refusal::atlas_size(w, h, pixels * 4, rgba.len());
        }
        let [gw, gh] = grid;
        if !(gw > 0 && gh > 0 && w.is_multiple_of(gw) && h.is_multiple_of(gh)) {
            refusal::atlas_grid(gw, gh, w, h);
        }
        Atlas { size, grid, rgba }
    }

    /// A non-grid atlas of `size` pixels for [`Region::Rect`] sub-rectangles.
    pub fn from_rgba(size: [u32; 2], rgba: Vec<u8>) -> Atlas {
        Atlas::new(size, [1, 1], rgba)
    }

    /// An atlas whose cells are flat colours, `cell` pixels square, `columns` across.
    pub fn flat(cell: u32, columns: u32, colours: &[[u8; 4]]) -> Atlas {
        let rows = (colours.len() as u32).div_ceil(columns).max(1);
        let size = [cell * columns, cell * rows];
        let mut rgba = Vec::with_capacity((size[0] * size[1] * 4) as usize);
        for y in 0..size[1] {
            for x in 0..size[0] {
                let index = (y / cell * columns + x / cell) as usize;
                rgba.extend(colours.get(index).copied().unwrap_or([0; 4]));
            }
        }
        Atlas::new(size, [columns, rows], rgba)
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn cells(&self) -> u32 {
        self.grid[0] * self.grid[1]
    }
    pub fn colour(&self, cell: u32) -> [u8; 4] {
        let step = [self.size[0] / self.grid[0], self.size[1] / self.grid[1]];
        self.pixel(cell % self.grid[0] * step[0], cell / self.grid[0] * step[1])
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * self.size[0] + x) * 4) as usize;
        self.rgba[at..at + 4].try_into().expect("rgba pixel")
    }

    fn region_uv_and_colour(&self, region: Region, flip: [bool; 2]) -> ([f32; 4], [u8; 4]) {
        let [aw, ah] = self.size;
        let (x, y, w, h) = match region {
            Region::Cell(c) => {
                if (c as u32) >= self.cells() {
                    refusal::cell(c, self.cells());
                }
                let (sw, sh) = (aw / self.grid[0], ah / self.grid[1]);
                (
                    (c as u32 % self.grid[0]) * sw,
                    (c as u32 / self.grid[0]) * sh,
                    sw,
                    sh,
                )
            }
            Region::Rect {
                x,
                y,
                width,
                height,
            } => {
                if !(width > 0
                    && height > 0
                    && x.checked_add(width).is_some_and(|e| e <= aw)
                    && y.checked_add(height).is_some_and(|e| e <= ah))
                {
                    refusal::region(x, y, width, height, aw, ah);
                }
                (x, y, width, height)
            }
        };
        let (mut u0, mut u1) = (x as f32 / aw as f32, (x + w) as f32 / aw as f32);
        let (mut v0, mut v1) = (y as f32 / ah as f32, (y + h) as f32 / ah as f32);
        if flip[0] {
            std::mem::swap(&mut u0, &mut u1);
        }
        if flip[1] {
            std::mem::swap(&mut v0, &mut v1);
        }
        ([u0, v0, u1, v1], self.pixel(x, y))
    }
}

const PAYLOAD: usize = 48;
const QUAD: [[f32; 2]; 6] = [
    [-0.5, -0.5],
    [0.5, -0.5],
    [0.5, 0.5],
    [-0.5, -0.5],
    [0.5, 0.5],
    [-0.5, 0.5],
];

fn encode_payload(a: [f32; 4], b: [f32; 4], c: [f32; 2], aux: u32, extra: u32) -> [u8; PAYLOAD] {
    let mut out = [0u8; PAYLOAD];
    for (i, f) in a.into_iter().chain(b).chain(c).enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&f.to_le_bytes());
    }
    out[40..44].copy_from_slice(&aux.to_le_bytes());
    out[44..48].copy_from_slice(&extra.to_le_bytes());
    out
}

fn pack_word1(kind: u32, blend: Blend, order: Order, glyph: u8, layer: i16) -> u32 {
    let blend_bits = blend as u32;
    let y_flag = u32::from(matches!(order, Order::Y)) << 6;
    (kind & 0xF)
        | (blend_bits << 4)
        | y_flag
        | ((glyph as u32) << 8)
        | ((layer as u16 as u32) << 16)
}

fn opaque_alpha(name: &'static str, blend: Blend, alpha: u8) {
    if blend == Blend::Opaque && alpha != 255 {
        refusal::alpha(name);
    }
}

fn pos(v: f32) -> bool {
    v.is_finite() && v > 0.0
}

fn shape_geometry(kind: ShapeKind) -> (u32, [f32; 4], [f32; 4]) {
    match kind {
        ShapeKind::Circle { radius: r } => {
            if !pos(r) {
                refusal::circle(r);
            }
            (KIND_CIRCLE, [0.0, 0.0, r, r], [r, 0.0, 0.0, 0.0])
        }
        ShapeKind::Ring {
            radius: r,
            width: w,
        } => {
            if !(pos(r) && pos(w)) {
                refusal::ring(r, w);
            }
            let o = r + w * 0.5;
            (KIND_RING, [0.0, 0.0, o, o], [r, w * 0.5, 0.0, 0.0])
        }
        ShapeKind::Arc {
            radius: r,
            width: w,
            from,
            to,
        } => {
            if !(pos(r) && pos(w) && from.is_finite() && to.is_finite()) {
                refusal::arc(r, w, from, to);
            }
            let o = r + w * 0.5;
            (KIND_ARC, [0.0, 0.0, o, o], [r, w * 0.5, from, to])
        }
        ShapeKind::Box { half: h, corner: c } => {
            if !(pos(h.x) && pos(h.y) && c.is_finite() && c >= 0.0 && c <= h.x.min(h.y)) {
                refusal::box_corner(h.x, h.y, c);
            }
            (KIND_BOX, [0.0, 0.0, h.x, h.y], [h.x, h.y, c, 0.0])
        }
        ShapeKind::Line { to, width: w } => {
            let len_sq = to.x * to.x + to.y * to.y;
            if !(to.x.is_finite() && to.y.is_finite() && pos(w)) {
                refusal::line(to.x, to.y, w);
            }
            if len_sq == 0.0 {
                return (
                    KIND_LINE,
                    [0.0, 0.0, w * 0.5, w * 0.5],
                    [0.0, 0.0, w * 0.5, 0.0],
                );
            }
            let (len, hw, cx, cy) = (sqrt(len_sq), w * 0.5, to.x * 0.5, to.y * 0.5);
            let (px, py) = ((to.y / len).abs() * hw, (to.x / len).abs() * hw);
            (
                KIND_LINE,
                [cx, cy, cx.abs() + px, cy.abs() + py],
                [to.x, to.y, hw, 0.0],
            )
        }
        ShapeKind::Capsule { to, radius: r } => {
            if !(to.x.is_finite() && to.y.is_finite() && pos(r)) {
                refusal::capsule(to.x, to.y, r);
            }
            let (cx, cy) = (to.x * 0.5, to.y * 0.5);
            (
                KIND_CAPSULE,
                [cx, cy, cx.abs() + r, cy.abs() + r],
                [to.x, to.y, r, 0.0],
            )
        }
    }
}

#[cfg(debug_assertions)]
#[derive(Default)]
struct DebugState {
    faults: u32,
    y_owners: OrderedSet<Owner>,
    keys: OrderedSet<u64>,
}

#[derive(Clone, Copy)]
struct Kind {
    register: fn(&Sprites, &mut Registrar<'_>, &mut shader::Parts),
    sync: fn(&mut Sprites, &Changes<'_>, &mut Records<'_>),
}

/// The producer that draws [`Sprite`], [`Shape`] and [`Number`] looks.
pub struct Sprites {
    atlas: Atlas,
    drawn: Option<([PipelineId; 3], GeometryId)>,
    kinds: [Option<Kind>; 2],
    /// Glyph payload handles have arbitrary generations and share the ordered index.
    glyph_cache: OrderedMap<PayloadId, [u8; PAYLOAD]>,
    #[cfg(debug_assertions)]
    debug: DebugState,
}

impl Sprites {
    /// A producer drawing sprites alone from `atlas`.
    #[allow(unexpected_cfgs)]
    pub fn new(atlas: Atlas) -> Sprites {
        let producer = Sprites {
            atlas,
            drawn: None,
            kinds: [None, None],
            glyph_cache: OrderedMap::new(),
            #[cfg(debug_assertions)]
            debug: DebugState::default(),
        };
        #[cfg(exact_2d_seed_shape)]
        return producer.shapes();
        #[cfg(not(exact_2d_seed_shape))]
        producer
    }

    /// Adds the shape looks and distance shader to this ordered stream.
    pub fn shapes(mut self) -> Self {
        self.kinds[0] = Some(Kind {
            register: Self::register_shapes,
            sync: Self::sync_shapes,
        });
        self
    }
    /// Adds number looks, their bitmap font, and shader to this ordered stream.
    pub fn numbers(mut self) -> Self {
        self.kinds[1] = Some(Kind {
            register: Self::register_numbers,
            sync: Self::sync_numbers,
        });
        self
    }

    /// A white atlas for a producer whose selected kinds need no game texture.
    pub fn without_atlas() -> Sprites {
        Sprites::new(Atlas::flat(1, 1, &[[255; 4]]))
    }

    /// The shared unit quad once registered.
    pub fn quad(&self) -> Option<GeometryId> {
        self.drawn.map(|(_, quad)| quad)
    }

    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn inject(&mut self, fault: Fault2d) {
        self.debug.faults |= 1 << (fault as u32);
        if fault == Fault2d::AlwaysKinds {
            self.kinds[0] = Some(Kind {
                register: Self::register_shapes,
                sync: Self::sync_shapes,
            });
            self.kinds[1] = Some(Kind {
                register: Self::register_numbers,
                sync: Self::sync_numbers,
            });
        }
    }

    fn fault(&self, _fault: Fault2d) -> bool {
        #[cfg(debug_assertions)]
        return self.debug.faults & (1 << (_fault as u32)) != 0;
        #[cfg(not(debug_assertions))]
        false
    }

    fn sort_key(&self, blend: Blend, layer: i16, order: Order, y: f32) -> u64 {
        let (eff_layer, eff_order) =
            if self.fault(Fault2d::BlendedEntityOrder) && blend != Blend::Opaque {
                (0, Order::Key(0))
            } else if self.fault(Fault2d::OrderByEntityIndex) && matches!(order, Order::Y) {
                (layer, Order::Key(0))
            } else {
                (layer, order)
            };
        if self.fault(Fault2d::TruncatedOrder) {
            let order = match eff_order {
                Order::Key(k) => Order::Key(k.clamp(-16_777_216, 16_777_215)),
                Order::Y => Order::Y,
            };
            return sort::pack(blend, eff_layer, order, y) & !127;
        }
        sort::pack(blend, eff_layer, eff_order, y)
    }

    fn set_part(
        &mut self,
        out: &mut Records<'_>,
        owner: &Owner,
        part: u32,
        sort: u64,
        payload: PayloadId,
        words: [u32; 2],
    ) {
        #[cfg(debug_assertions)]
        if self.fault(Fault2d::OneDrawPerRecord) {
            self.debug.keys.insert(sort);
        }
        out.set(
            owner,
            part,
            Draw::new(sort)
                .payload(payload)
                .words(words)
                .ordered_by_pose(
                    (words[1] & FLAG_ORDER_Y) != 0
                        && !self.fault(Fault2d::FullResort)
                        && !self.fault(Fault2d::OwnerPoseNotifications),
                ),
        );
    }

    fn note_y(&mut self, order: Order, owner: &Owner) {
        #[cfg(debug_assertions)]
        if matches!(order, Order::Y) {
            self.debug.y_owners.insert(owner.clone());
        }
        #[cfg(not(debug_assertions))]
        let _ = (order, owner);
    }

    fn remove_part(out: &mut Records<'_>, owner: &Owner, part: u32) {
        if let Some(id) = out.remove(owner, part).and_then(|r| r.payload) {
            out.free_payload(id);
        }
    }

    fn sync_sprite(
        &mut self,
        out: &mut Records<'_>,
        owner: &Owner,
        sprite: Option<&Sprite>,
        extra: u32,
        y: f32,
    ) {
        let Some(s) = sprite else {
            return Self::remove_part(out, owner, PART_SPRITE);
        };
        if !self.fault(Fault2d::SkipRefusals) {
            opaque_alpha("Sprite tint", s.blend, s.tint[3]);
        }
        let (region, pivot, flip) = if self.fault(Fault2d::IgnoreFlipPivotRegion) {
            (Region::Cell(0), Vec2::new(0.5, 0.5), [false, false])
        } else {
            (s.region, s.pivot, s.flip)
        };
        let (uv, sample) = self.atlas.region_uv_and_colour(region, flip);
        let bytes = encode_payload(
            [s.size.x, s.size.y, pivot.x, pivot.y],
            uv,
            [0.0, 0.0],
            u32::from_le_bytes(sample),
            extra,
        );
        let held = out.record(owner, PART_SPRITE).and_then(|r| r.payload);
        let payload = Self::upsert(out, held, &bytes);
        let sort = self.sort_key(s.blend, s.layer, s.order, y);
        let words = [
            u32::from_le_bytes(s.tint),
            pack_word1(KIND_SPRITE, s.blend, s.order, 0, s.layer),
        ];
        self.set_part(out, owner, PART_SPRITE, sort, payload, words);
        self.note_y(s.order, owner);
    }

    fn sync_shape(&mut self, out: &mut Records<'_>, owner: &Owner, shape: Option<&Shape>, y: f32) {
        let Some(s) = shape else {
            out.remove(owner, PART_RIM);
            return Self::remove_part(out, owner, PART_SHAPE);
        };
        if !self.fault(Fault2d::SkipRefusals) {
            opaque_alpha("Shape fill", s.blend, s.fill[3]);
            if let Some(o) = s.outline {
                opaque_alpha("Shape outline", s.blend, o.colour[3]);
            }
        }
        let mut kind = s.kind;
        if self.fault(Fault2d::SkipRefusals) {
            if let ShapeKind::Box { half, corner } = &mut kind {
                *corner = corner.min(half.x).min(half.y);
            }
        }
        let (mut kind_id, bbox, mut params) = shape_geometry(kind);
        if self.fault(Fault2d::CircleAsBox) && kind_id == KIND_CIRCLE {
            kind_id = KIND_CIRCLE_AS_BOX;
        }
        if self.fault(Fault2d::CircleAsBox)
            && kind_id == KIND_LINE
            && params[0] == 0.0
            && params[1] == 0.0
        {
            kind_id = KIND_CIRCLE_AS_BOX;
            params[0] = params[2];
        }
        let (ow, ocol) = s.outline.map_or((0.0, [0; 4]), |o| {
            if !(o.width.is_finite() && o.width >= 0.0) {
                refusal::outline(o.width);
            }
            (o.width, o.colour)
        });
        if s.blend != Blend::Opaque || self.fault(Fault2d::RimWritesDepth) {
            out.remove(owner, PART_RIM);
        }
        let bytes = encode_payload(bbox, params, [ow, 0.0], u32::from_le_bytes(ocol), 0);
        let held = out.record(owner, PART_SHAPE).and_then(|r| r.payload);
        let payload = Self::upsert(out, held, &bytes);
        let sort = self.sort_key(s.blend, s.layer, s.order, y);
        let words = [
            u32::from_le_bytes(s.fill),
            pack_word1(kind_id, s.blend, s.order, 0, s.layer),
        ];
        self.set_part(out, owner, PART_SHAPE, sort, payload, words);
        if s.blend == Blend::Opaque && !self.fault(Fault2d::RimWritesDepth) {
            let sort = self.sort_key(Blend::Alpha, s.layer, s.order, y);
            self.set_part(
                out,
                owner,
                PART_RIM,
                sort,
                payload,
                [words[0], words[1] | FLAG_RIM],
            );
        }
        self.note_y(s.order, owner);
    }

    fn remove_number_from(&mut self, out: &mut Records<'_>, owner: &Owner, mut idx: u32) {
        while let Some(old) = out.remove(owner, PART_NUMBER_BASE + idx) {
            if let Some(id) = old.payload {
                self.glyph_cache.remove(&id);
                out.free_payload(id);
            }
            idx += 1;
        }
    }

    fn upsert(out: &mut Records<'_>, held: Option<PayloadId>, bytes: &[u8; PAYLOAD]) -> PayloadId {
        match held {
            Some(id) => {
                out.update_payload(id, bytes);
                id
            }
            None => out.payload(bytes),
        }
    }

    #[cfg(debug_assertions)]
    fn rekey_owner_y(&mut self, out: &mut Records<'_>, owner: &Owner, y: f32, force: bool) {
        let ignore_y = self.fault(Fault2d::OrderByEntityIndex);
        let mut update = |part: u32| {
            let Some(rec) = out.record(owner, part) else {
                return false;
            };
            if (rec.words[1] & FLAG_ORDER_Y) != 0 {
                let next = if ignore_y {
                    rec.sort
                } else {
                    sort::rekey_y(rec.sort, y)
                };
                if force || next != rec.sort {
                    self.set_part(
                        out,
                        owner,
                        part,
                        next,
                        rec.payload.expect("payload"),
                        rec.words,
                    );
                }
            }
            true
        };
        update(PART_SPRITE);
        update(PART_SHAPE);
        update(PART_RIM);
        let mut idx = 0u32;
        while update(PART_NUMBER_BASE + idx) {
            idx += 1;
        }
    }
}

impl Sprites {
    fn register_shapes(&self, r: &mut Registrar<'_>, parts: &mut shader::Parts) {
        r.look::<Shape>();
        shader::shapes(
            parts,
            self.fault(Fault2d::NarrowEdge),
            self.fault(Fault2d::UnwrappedArc),
            self.fault(Fault2d::RimWritesDepth),
            self.fault(Fault2d::RadialCaps),
        );
    }
    fn register_numbers(&self, r: &mut Registrar<'_>, parts: &mut shader::Parts) {
        r.look::<Number>();
        r.texture(3, FONT_ATLAS_SIZE, font::font_atlas_rgba());
        shader::numbers(parts);
    }
    fn sync_shapes(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, shape) in changes.of::<Shape>() {
            self.sync_shape(out, owner, shape, changes.pose(owner).translation.y);
        }
    }
    fn sync_numbers(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, number) in changes.of::<Number>() {
            let Some(number) = number else {
                self.remove_number_from(out, owner, 0);
                continue;
            };
            if !pos(number.size) {
                refusal::number(number.size);
            }
            let blend = number.blend;
            opaque_alpha("Number colour", blend, number.colour[3]);
            let glyphs = font::format_number(number, self.fault(Fault2d::IgnoreFormats));
            let (gh, gw) = (
                number.size,
                number.size * (GLYPH_SIZE[0] as f32 / GLYPH_SIZE[1] as f32),
            );
            let advance = number.size * ((GLYPH_SIZE[0] + 1) as f32 / GLYPH_SIZE[1] as f32);
            let (aw, cw) = (FONT_ATLAS_SIZE[0] as f32, GLYPH_SIZE[0] as f32);
            let sort = self.sort_key(
                blend,
                number.layer,
                number.order,
                changes.pose(owner).translation.y,
            );
            let rewrite_all = self.fault(Fault2d::RewriteAllGlyphs);
            for (i, &(glyph_idx, col)) in glyphs.iter().enumerate() {
                let part = PART_NUMBER_BASE
                    + if self.fault(Fault2d::GlyphsFromLeft) {
                        (glyphs.len() - 1 - i) as u32
                    } else {
                        col
                    };
                let (u0, u1) = (glyph_idx as f32 * cw / aw, (glyph_idx + 1) as f32 * cw / aw);
                let bytes = encode_payload(
                    [gw, gh, 0.0, 0.5],
                    [u0, 0.0, u1, 1.0],
                    [-(col as f32 + 1.0) * advance, 0.0],
                    0,
                    0,
                );
                let words = [
                    u32::from_le_bytes(number.colour),
                    pack_word1(KIND_DIGIT, blend, number.order, glyph_idx, number.layer),
                ];
                let existing = out.record(owner, part);
                let same = !rewrite_all
                    && existing.is_some_and(|r| {
                        r.sort == sort
                            && r.words == words
                            && r.payload.and_then(|id| self.glyph_cache.get(&id)) == Some(&bytes)
                    });
                if !same {
                    let payload = Self::upsert(out, existing.and_then(|r| r.payload), &bytes);
                    self.glyph_cache.insert(payload, bytes);
                    self.set_part(out, owner, part, sort, payload, words);
                }
            }
            self.remove_number_from(out, owner, glyphs.len() as u32);
            self.note_y(number.order, owner);
        }
    }
}

impl Producer for Sprites {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("sprites");
        r.look::<Sprite>();
        if self.fault(Fault2d::FullResort) || self.fault(Fault2d::OwnerPoseNotifications) {
            r.poses();
        } else if self.fault(Fault2d::OrderByEntityIndex) {
            r.pose_order(|sort, _| sort);
        } else {
            r.pose_order(|sort, pose| sort::rekey_y(sort, pose.translation.y));
        }
        let mut parts = shader::Parts::default();
        for kind in self.kinds.into_iter().flatten() {
            (kind.register)(self, r, &mut parts);
        }
        r.shader(shader::source(parts));
        r.payload(PAYLOAD);
        r.texture(1, self.atlas.size, self.atlas.rgba.clone());
        r.sampler(2, Filter::Nearest);
        let layout = [VertexFormat::Float32x2];
        let quad = QUAD
            .iter()
            .flatten()
            .flat_map(|f| f.to_le_bytes())
            .collect();
        let quad = r.geometry(&layout, quad, None);
        let base = || {
            Pipeline::new(Role::Color, "sprite_vertex", &layout)
                .fragment("sprite_fragment")
                .blend(CoreBlend::Alpha)
        };
        self.drawn = Some((
            [
                r.pipeline(base().depth_write(true)),
                r.pipeline(base().depth_write(false)),
                r.pipeline(base().blend(CoreBlend::Add).depth_write(false)),
            ],
            quad,
        ));
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        let extra = if self.fault(Fault2d::AddressInPayload) {
            self as *const Sprites as usize as u32
        } else {
            0
        };

        for (owner, sprite) in changes.of::<Sprite>() {
            self.sync_sprite(out, owner, sprite, extra, changes.pose(owner).translation.y);
        }
        for kind in self.kinds.into_iter().flatten() {
            (kind.sync)(self, changes, out);
        }

        #[cfg(debug_assertions)]
        if self.fault(Fault2d::FullResort) && changes.changed_poses().next().is_some() {
            for owner in self.debug.y_owners.iter().cloned().collect::<Vec<_>>() {
                self.rekey_owner_y(out, &owner, 0.0, true);
            }
            return;
        }
        #[cfg(debug_assertions)]
        for (owner, pose) in changes.changed_poses() {
            self.rekey_owner_y(out, owner, pose.translation.y, false);
        }
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let ([opaque, alpha, add], quad) = self.drawn.expect("a registered producer");
        #[cfg(debug_assertions)]
        if self.fault(Fault2d::OneDrawPerRecord) {
            let keys: Vec<_> = self.debug.keys.iter().copied().collect();
            for key in keys.iter().cycle().take(pass.records() as usize) {
                let key = *key;
                let pipe = if key < sort::ALPHA_KEYS.start {
                    opaque
                } else {
                    alpha
                };
                pass.draw(Batch::new(pipe, quad).keys(key..key + 1));
            }
            return;
        }
        pass.draw(Batch::new(opaque, quad).keys(sort::OPAQUE_KEYS));
        pass.draw(Batch::new(alpha, quad).keys(sort::ALPHA_KEYS));
        pass.draw(Batch::new(add, quad).keys(sort::ADD_KEYS));
    }

    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        out.each(|posed| {
            let p = posed.payload;
            let f = |at: usize| f32::from_le_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]]);
            let word1 = posed.record.words[1];
            if word1 & FLAG_RIM != 0 {
                return None;
            }
            let (kind, layer) = (word1 & 0xF, (word1 >> 16) as u16 as i16 as i32);
            let colour = posed.record.words[0].to_le_bytes();
            let (x0, y0, x1, y1, tint) = if kind <= KIND_DIGIT {
                let tint = if kind == KIND_SPRITE {
                    [0, 1, 2, 3]
                        .map(|c| ((p[40 + c] as u32 * colour[c] as u32 * 2 + 255) / 510) as u8)
                } else {
                    colour
                };
                (
                    -f(8) * f(0) + f(32),
                    -f(12) * f(4) + f(36),
                    (1.0 - f(8)) * f(0) + f(32),
                    (1.0 - f(12)) * f(4) + f(36),
                    tint,
                )
            } else {
                let (cx, cy, hx, hy) = (f(0), f(4), f(8) + f(32), f(12) + f(32));
                (cx - hx, cy - hy, cx + hx, cy + hy, colour)
            };
            let mut rect = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for [lx, ly] in [[x0, y0], [x1, y0], [x1, y1], [x0, y1]] {
                let [x, y, _] = view.project(posed.pose.transform(Vec3::new(lx, ly, 0.0)))?;
                rect = [
                    rect[0].min(x),
                    rect[1].min(y),
                    rect[2].max(x),
                    rect[3].max(y),
                ];
            }
            let center = Vec3::new((x0 + x1) * 0.5, (y0 + y1) * 0.5, 0.0);
            let depth = view.project(posed.pose.transform(center))?[2];
            Some(Placed::new(rect, depth).layer(layer).tint(tint))
        });
    }
}

#[cfg(test)]
#[path = "../tests/fields/mod.rs"]
mod fields;
