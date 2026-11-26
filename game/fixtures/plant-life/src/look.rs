//! What each thing in the garden is drawn as: the one place a crop, its stage and
//! its fruit, the gardener and the scenery become shapes. Every part is a lit
//! primitive in the plant's or the gardener's frame; a later picture swaps a
//! crop's primitives for a model here, and nowhere else.

use crate::balance::{crop, CHILLED, FROZEN, GOLD, KINDS, RAINBOW, SHOCKED, WET};
use exact_game_3d::{Material, MaterialId, Shape, ShapeId, Solid, Solids, Vertex};
use exact_game_core::math::{sin_cos, Pose, Quat, Vec3};

/// The shapes a picture is drawn with, in the order [`solids`] registers them.
pub const PLANE: ShapeId = ShapeId(0);
pub const CUBE: ShapeId = ShapeId(1);
pub const BALL: ShapeId = ShapeId(2);
pub const ROD: ShapeId = ShapeId(3);
pub const CONE: ShapeId = ShapeId(4);
pub const LEAF: ShapeId = ShapeId(5);

/// The materials, in the order [`solids`] registers them; a part's colour is its own.
pub const MATTE: MaterialId = MaterialId(0);
pub const GLOSS: MaterialId = MaterialId(1);
pub const METAL: MaterialId = MaterialId(2);
pub const FOLIAGE: MaterialId = MaterialId(3);

/// One primitive of something drawn: its shape and material, its pose in its
/// owner's frame (a unit shape scaled to its size), and its colour, linear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub shape: ShapeId,
    pub material: MaterialId,
    pub pose: Pose,
    pub colour: [f32; 3],
    pub glow: f32,
}

impl Part {
    /// A matte part of scenery of a colour.
    pub fn scenery(shape: ShapeId, colour: [f32; 3]) -> Part {
        Part::new(shape, MATTE, colour)
    }

    fn new(shape: ShapeId, material: MaterialId, colour: [f32; 3]) -> Part {
        Part {
            shape,
            material,
            pose: Pose::IDENTITY,
            colour,
            glow: 0.0,
        }
    }

    /// Sized `size` and centred at `at`, in its owner's frame.
    pub fn at(mut self, at: Vec3, size: Vec3) -> Part {
        self.pose.translation = at;
        self.pose.scale = size;
        self
    }

    /// Turned about `axis` by `angle` radians about its own centre.
    pub fn turned(mut self, axis: Vec3, angle: f32) -> Part {
        self.pose.rotation = Quat::from_axis_angle(axis, angle) * self.pose.rotation;
        self
    }

    /// The part placed in the world by its owner's pose.
    pub fn placed(&self, owner: Pose) -> Pose {
        owner.compose(self.pose)
    }

    /// The solid it draws.
    pub fn solid(&self) -> Solid {
        let [r, g, b] = self.colour;
        let mut solid = Solid::new(self.shape, self.material).base([r, g, b, 1.0]);
        if self.glow > 0.0 {
            solid.over.emissive = Some([r * self.glow, g * self.glow, b * self.glow]);
        }
        solid
    }
}

/// An sRGB colour as the linear one the shading reads (a square stands in for
/// the transfer curve: this is a palette, not a measurement).
pub const fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [linear(r), linear(g), linear(b)]
}

const fn linear(c: u8) -> f32 {
    (c as f32 / 255.0) * (c as f32 / 255.0)
}

/// The producer of the garden's solids, given its shapes and materials.
pub fn solids() -> Solids {
    let mut solids = Solids::new();
    solids.shape(Shape::plane(0.5, 0.5));
    solids.shape(Shape::cuboid(Vec3::splat(0.5)));
    solids.shape(Shape::sphere(0.5, 14));
    solids.shape(Shape::cylinder(0.5, 0.5, 12));
    solids.shape(cone(10));
    solids.shape(leaf());
    solids.material(Material::new([1.0; 3]).roughness(0.9));
    solids.material(Material::new([1.0; 3]).roughness(0.35));
    solids.material(Material::new([1.0; 3]).metallic(1.0).roughness(0.3));
    solids.material(Material::new([1.0; 3]).roughness(0.7).double_sided(true));
    solids
}

/// A cone of radius one half standing from y = 0 to its apex at y = 1.
fn cone(segments: u32) -> Shape {
    let mut vertices = vec![Vertex::new(Vec3::Y, Vec3::Y)];
    for i in 0..segments {
        let (sin, cos) = sin_cos(i as f32 / segments as f32 * core::f32::consts::TAU);
        let slope = Vec3::new(cos, 0.5, sin);
        let normal = slope / slope.length();
        vertices.push(Vertex::new(Vec3::new(cos * 0.5, 0.0, sin * 0.5), normal));
    }
    let mut indices = Vec::new();
    for i in 0..segments {
        indices.extend([0, 1 + (i + 1) % segments, 1 + i]);
    }
    Shape { vertices, indices }
}

/// A leaf: a diamond in the xy plane from its stem at the origin to its tip at
/// y = 1, half a unit wide, drawn from both sides.
fn leaf() -> Shape {
    let corners = [(0.0, 0.0), (0.25, 0.45), (0.0, 1.0), (-0.25, 0.45)];
    Shape {
        vertices: corners
            .map(|(x, y)| Vertex::new(Vec3::new(x, y, 0.0), Vec3::Z))
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}

/// How a crop stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// Leaves fanning from the ground over a root.
    Root,
    /// A low round bush.
    Bush,
    /// A staked stem with leaf clusters.
    Staked,
    /// A tall stalk with long leaves.
    Stalk,
    /// Leaves spread on the ground.
    Ground,
    /// A trunk under a round crown.
    Tree,
    /// Three tall canes.
    Canes,
    /// A tall thin trunk under fronds.
    Palm,
    /// A ribbed column with arms.
    Cactus,
    /// Two posts and a rail under a leafy vine.
    Vine,
}

/// A crop's look: how it stands, its leaves' colour, its fruit's colour, shape and
/// size in metres at its base weight.
struct CropLook {
    form: Form,
    leaves: [f32; 3],
    fruit: [f32; 3],
    fruit_shape: ShapeId,
    fruit_size: [f32; 3],
}

macro_rules! looks {
    ($($form:ident $lr:literal $lg:literal $lb:literal, $fr:literal $fg:literal $fb:literal,
       $shape:ident $x:literal $y:literal $z:literal;)*) => {
        /// Each crop's look, by its kind.
        const LOOKS: [CropLook; KINDS] = [$(CropLook {
            form: Form::$form,
            leaves: rgb($lr, $lg, $lb),
            fruit: rgb($fr, $fg, $fb),
            fruit_shape: $shape,
            fruit_size: [$x, $y, $z],
        }),*];
    };
}

// form, leaves' sRGB, fruit's sRGB, fruit's shape and size in metres, by kind
looks! {
    Root 70 150 60, 235 120 30, CONE 0.14 0.32 0.14;
    Bush 50 130 55, 215 30 45, BALL 0.1 0.11 0.1;
    Bush 40 105 70, 60 80 190, BALL 0.07 0.07 0.07;
    Staked 55 125 45, 220 50 35, BALL 0.14 0.12 0.14;
    Stalk 90 155 55, 240 200 60, BALL 0.09 0.3 0.09;
    Ground 60 130 50, 40 120 50, BALL 0.6 0.42 0.42;
    Ground 70 120 40, 235 125 25, BALL 0.55 0.38 0.55;
    Tree 55 120 45, 200 30 35, BALL 0.12 0.12 0.12;
    Canes 110 170 70, 170 200 90, CONE 0.16 0.5 0.16;
    Palm 60 140 60, 110 70 40, BALL 0.22 0.24 0.22;
    Cactus 60 140 80, 230 70 110, BALL 0.14 0.17 0.14;
    Cactus 80 150 90, 225 40 140, BALL 0.2 0.26 0.2;
    Tree 35 100 45, 250 170 40, BALL 0.16 0.2 0.14;
    Vine 70 140 50, 110 40 120, BALL 0.18 0.24 0.18;
}

fn look(kind: u8) -> &'static CropLook {
    &LOOKS[kind as usize]
}

const SOIL: [f32; 3] = rgb(90, 60, 38);
const WOOD: [f32; 3] = rgb(120, 85, 50);
const STEM: [f32; 3] = rgb(80, 130, 50);

/// A point or a size in an owner's frame.
pub const fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// A plant's parts in its frame (its anchor on the ground), for a crop at a stage,
/// grown `grown` of the way from seed (0) to mature (1): a mound, then a sprout,
/// then its crop's form at its size so far.
pub fn plant(kind: u8, stage: u8, grown: f32, watered: bool) -> Vec<Part> {
    let c = look(kind);
    let soil = if watered { rgb(60, 40, 28) } else { SOIL };
    let mut parts = vec![Part::new(BALL, MATTE, soil).at(v(0.0, 0.0, 0.0), v(0.7, 0.16, 0.7))];
    let leaf = |at: Vec3, size: f32, tilt: f32, turn: f32| {
        Part::new(LEAF, FOLIAGE, c.leaves)
            .at(at, Vec3::splat(size))
            .turned(Vec3::Z, tilt)
            .turned(Vec3::Y, turn)
    };
    if stage == 0 {
        let size = 0.15 + 0.25 * grown.clamp(0.0, 1.0);
        for turn in [0.3f32, 2.4] {
            parts.push(leaf(v(0.0, 0.05, 0.0), size, 0.6, turn));
        }
        return parts;
    }
    let h = crop(kind).height * (0.3 + 0.7 * grown.clamp(0.0, 1.0)).min(1.0);
    let s = h / crop(kind).height;
    let ball = |at: Vec3, size: Vec3, colour| Part::new(BALL, MATTE, colour).at(at, size);
    let rod = |at: Vec3, size: Vec3, colour| Part::new(ROD, MATTE, colour).at(at, size);
    let leaves = c.leaves;
    match c.form {
        Form::Root => {
            for i in 0..5 {
                parts.push(leaf(v(0.0, 0.05, 0.0), 0.45 * s, 0.35, i as f32 * 1.26));
            }
        }
        Form::Bush => parts.push(ball(v(0.0, 0.25 * h, 0.0), v(0.9, 0.6, 0.9) * h, leaves)),
        Form::Staked => {
            parts.push(rod(v(0.0, 0.5 * h, 0.0), v(0.05, h, 0.05), STEM));
            parts.push(rod(v(0.12, 0.55 * h, 0.0), v(0.03, 1.1 * h, 0.03), WOOD));
            for (i, y) in [0.45f32, 0.7, 0.92].into_iter().enumerate() {
                let size = v(0.5, 0.3, 0.5) * h * (1.1 - 0.2 * i as f32);
                parts.push(ball(v(0.0, y * h, 0.0), size, leaves));
            }
        }
        Form::Stalk => {
            parts.push(rod(v(0.0, 0.5 * h, 0.0), v(0.07, h, 0.07), STEM));
            for i in 0..6 {
                let at = v(0.0, (0.2 + 0.13 * i as f32) * h, 0.0);
                parts.push(leaf(at, 0.5 * h, 1.0, i as f32 * 2.2));
            }
        }
        Form::Ground => {
            for i in 0..6 {
                parts.push(leaf(v(0.0, 0.04, 0.0), 0.55 * s, 1.3, i as f32 * 1.05));
            }
        }
        Form::Tree => {
            parts.push(rod(
                v(0.0, 0.3 * h, 0.0),
                v(0.12, 0.6 * h, 0.12) * s.max(0.5),
                WOOD,
            ));
            parts.push(ball(v(0.0, 0.72 * h, 0.0), v(0.75, 0.6, 0.75) * h, leaves));
        }
        Form::Canes => {
            for (x, z) in [(0.0, 0.0), (0.15, 0.08), (-0.1, 0.12)] {
                parts.push(rod(v(x, 0.5 * h, z), v(0.07, h, 0.07), leaves));
            }
            for i in 0..4 {
                let at = v(0.0, (0.5 + 0.12 * i as f32) * h, 0.0);
                parts.push(leaf(at, 0.35 * s, 1.2, i as f32 * 1.6));
            }
        }
        Form::Palm => {
            parts.push(rod(v(0.0, 0.45 * h, 0.0), v(0.12, 0.9 * h, 0.12), WOOD));
            for i in 0..6 {
                parts.push(leaf(v(0.0, 0.88 * h, 0.0), 0.9 * s, 1.9, i as f32 * 1.05));
            }
        }
        Form::Cactus => {
            let thick = s.max(0.6);
            parts.push(rod(
                v(0.0, 0.45 * h, 0.0),
                v(0.3, 0.9 * h, 0.3) * thick,
                leaves,
            ));
            parts.push(ball(v(0.0, 0.9 * h, 0.0), Vec3::splat(0.3) * thick, leaves));
            for side in [-1.0f32, 1.0] {
                let at = v(0.25 * side * s, 0.55 * h, 0.0);
                parts.push(rod(at, v(0.14, 0.35 * h, 0.14), leaves));
            }
        }
        Form::Vine => {
            for x in [-0.4f32, 0.4] {
                parts.push(rod(v(x, 0.5 * h, 0.0), v(0.06, h, 0.06), WOOD));
            }
            let rail = rod(v(0.0, h, 0.0), v(0.04, 0.85, 0.04), WOOD);
            parts.push(rail.turned(Vec3::Z, core::f32::consts::FRAC_PI_2));
            parts.push(ball(v(0.0, 0.85 * h, 0.0), v(1.0, 0.45, 0.5) * h, leaves));
        }
    }
    parts
}

/// A fruit's one part in its own frame, at its size (√ of its weight's ratio)
/// and ripened `ripened` of the way from set (0) to ripe (1).
pub fn fruit(kind: u8, ripe: bool, muts: u8, size: f32, ripened: f32) -> Part {
    let c = look(kind);
    let grown = if ripe {
        1.0
    } else {
        0.35 + 0.55 * ripened.clamp(0.0, 1.0)
    };
    let unripe = rgb(120, 170, 70);
    let mut colour = if ripe {
        c.fruit
    } else {
        mix(unripe, c.fruit, 0.6 * ripened.clamp(0.0, 1.0))
    };
    let mut material = GLOSS;
    let mut glow: f32 = 0.0;
    if ripe {
        if muts & GOLD != 0 {
            (colour, material) = (rgb(255, 200, 80), METAL);
        }
        if muts & RAINBOW != 0 {
            (colour, glow) = (rgb(230, 120, 255), 0.6);
        }
        if muts & CHILLED != 0 {
            colour = mix(colour, rgb(170, 215, 255), 0.45);
        }
        if muts & FROZEN != 0 {
            (colour, glow) = (mix(colour, rgb(220, 240, 255), 0.7), glow.max(0.25));
        }
        if muts & SHOCKED != 0 {
            (colour, glow) = (mix(colour, rgb(255, 240, 120), 0.4), 1.0);
        }
    }
    let mut part = Part::new(c.fruit_shape, material, colour);
    part.glow = glow;
    let [x, y, z] = c.fruit_size;
    let scale = v(x, y, z) * (size * grown);
    let at = if c.fruit_shape == CONE {
        // A root or a shoot hangs from its top.
        part = part.turned(Vec3::X, core::f32::consts::PI);
        Vec3::new(0.0, scale.y * 0.5, 0.0)
    } else {
        Vec3::ZERO
    };
    part = part.at(at, scale);
    if ripe && muts & WET != 0 {
        part.material = GLOSS;
        part.colour = mix(part.colour, [0.0; 3], 0.15);
    }
    part
}

/// The colour of a crop's ripe fruit.
pub fn fruit_colour(kind: u8) -> [f32; 3] {
    look(kind).fruit
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// The gardener's hands' tool for a gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Nothing,
    Can,
    Pouch,
    Seed,
}

/// The gardener's parts in their frame (feet at the origin, facing +z): legs that
/// swing with the stride's phase as fast as they walk, arms that swing against
/// them or reach while a gesture lasts (`reach` from 0 to 1 and back), and the
/// tool the gesture holds.
pub fn gardener(stride: f32, pace: f32, reach: f32, held: Held) -> Vec<Part> {
    let shirt = rgb(70, 110, 170);
    let straw = rgb(230, 200, 120);
    let (trousers, skin) = (rgb(70, 60, 50), rgb(230, 185, 150));
    let (swing, _) = sin_cos(stride);
    let swing = swing * 0.6 * pace;
    let part = |shape, colour, at, size| Part::new(shape, MATTE, colour).at(at, size);
    let mut parts = Vec::with_capacity(10);
    for side in [-1.0f32, 1.0] {
        let leg = part(ROD, trousers, v(0.11 * side, 0.4, 0.0), v(0.13, 0.8, 0.13));
        parts.push(leg.turned(Vec3::X, swing * side));
    }
    parts.push(part(ROD, shirt, v(0.0, 1.05, 0.0), v(0.42, 0.55, 0.26)));
    parts.push(part(BALL, skin, v(0.0, 1.5, 0.0), Vec3::splat(0.3)));
    parts.push(part(ROD, straw, v(0.0, 1.62, 0.0), v(0.62, 0.03, 0.62)));
    parts.push(part(ROD, straw, v(0.0, 1.7, 0.0), v(0.3, 0.14, 0.3)));
    for side in [-1.0f32, 1.0] {
        let angle = -swing * side - 1.4 * reach;
        let (sin, cos) = sin_cos(angle);
        let hand = v(0.27 * side, 1.28 - 0.25 * cos, -0.25 * sin);
        let arm = v(0.27 * side, 1.28 - 0.125 * cos, -0.125 * sin);
        parts.push(part(ROD, shirt, arm, v(0.1, 0.5, 0.1)).turned(Vec3::X, angle));
        if side > 0.0 {
            parts.extend(match held {
                Held::Nothing => None,
                Held::Can => {
                    Some(Part::new(ROD, METAL, rgb(120, 150, 170)).at(hand, v(0.2, 0.22, 0.2)))
                }
                Held::Pouch => Some(part(CUBE, rgb(150, 100, 160), hand, Vec3::splat(0.14))),
                Held::Seed => Some(part(BALL, rgb(200, 170, 100), hand, Vec3::splat(0.07))),
            });
        }
    }
    parts
}
