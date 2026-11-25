//! Lit 3D (LLP 1183.007): solids of a physically based material under a sun, a
//! fill and the environment, drawn into a lit view's float scene.
//!
//! A game gives a [`Solids`] producer its shapes ([`Shape`]: the primitives, or
//! its own) and its materials ([`Material`]), lists [`list`] in its registration,
//! and writes looks in `present`: a [`Solid`] on each thing drawn, and once, in
//! the world's scope, a [`Sun`], a [`Fill`] and an [`Environment`]. A solid is
//! drawn at its owner's pose: an entity's world pose, or an instance's `Place`.
//!
//! Shading is in linear light with physical units: illuminance in lux, sky,
//! emission and the scene's values in candela a square metre. A lit view
//! (`View::lit`) under a `Post::lit` producer draws solids; its effects expose
//! and tone-map the scene (`Grade`, `ToneMap`). A view that is not lit does not
//! show them.
//!
//! Every owner of a material shares its payload; a solid that overrides a
//! parameter ([`Override`]) has one of its own. The crate saves nothing.
#![forbid(unsafe_code)]

mod producer;
mod shapes;

use exact_game_core::components;
use exact_game_core::math::Vec3;

pub use producer::Solids;
#[doc(hidden)]
pub use producer::SolidsFault;
pub use shapes::{Shape, Vertex};

/// A shape a [`Solids`] producer was given: its place among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ShapeId(pub u32);

/// A material a [`Solids`] producer was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MaterialId(pub u32);

/// How a material's alpha is used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    /// Alpha is ignored.
    Opaque,
    /// A fragment whose alpha is below the threshold is not drawn.
    CutOut(f32),
    /// Covers what is behind by its alpha. Refused until the core draws blended
    /// surfaces back to front (LLP 1183.007 L7).
    Blended,
}

/// A physically based material, metallic and roughness (LLP 1183.007 L7), without
/// pictures. Colours are linear.
///
/// It is made by [`Material::new`] and its methods, so it can gain a field
/// (pictures, whether it casts and receives shadows) without breaking a game:
///
/// ```
/// use exact_game_3d::{AlphaMode, Material};
/// let leaf = Material::new([0.2, 0.6, 0.2]).alpha(AlphaMode::CutOut(0.5));
/// let gold = Material::new([1.0, 0.78, 0.34]).metallic(1.0).roughness(0.3);
/// # let _ = (leaf.double_sided(true), gold);
/// ```
///
/// A literal is refused outside this crate:
///
/// ```compile_fail
/// use exact_game_3d::{AlphaMode, Material};
/// let m = Material {
///     base: [1.0; 4],
///     metallic: 0.0,
///     roughness: 0.5,
///     emissive: [0.0; 3],
///     alpha: AlphaMode::Opaque,
///     double_sided: false,
/// };
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Material {
    /// Base colour and alpha, each in 0..=1.
    pub base: [f32; 4],
    /// 0 for a dielectric, 1 for a metal.
    pub metallic: f32,
    /// 0 is a mirror, 1 fully rough.
    pub roughness: f32,
    /// Light the surface gives off, in candela a square metre.
    pub emissive: [f32; 3],
    pub alpha: AlphaMode,
    /// Whether its back faces are drawn, lit from their own side.
    pub double_sided: bool,
}

impl Material {
    /// An opaque, single-sided dielectric of `base` colour, roughness one half,
    /// giving off nothing.
    pub fn new(base: [f32; 3]) -> Material {
        Material {
            base: [base[0], base[1], base[2], 1.0],
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0; 3],
            alpha: AlphaMode::Opaque,
            double_sided: false,
        }
    }

    pub fn metallic(mut self, metallic: f32) -> Material {
        self.metallic = metallic;
        self
    }

    pub fn roughness(mut self, roughness: f32) -> Material {
        self.roughness = roughness;
        self
    }

    pub fn emissive(mut self, emissive: [f32; 3]) -> Material {
        self.emissive = emissive;
        self
    }

    pub fn alpha(mut self, alpha: AlphaMode) -> Material {
        self.alpha = alpha;
        self
    }

    pub fn double_sided(mut self, double_sided: bool) -> Material {
        self.double_sided = double_sided;
        self
    }
}

/// Parameters one solid draws with in place of its material's: a team's colour.
/// Each that is `None` is the material's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Override {
    pub base: Option<[f32; 4]>,
    pub metallic: Option<f32>,
    pub roughness: Option<f32>,
    pub emissive: Option<[f32; 3]>,
}

/// A shape drawn with a material at its owner's pose.
#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub shape: ShapeId,
    pub material: MaterialId,
    pub over: Override,
}

impl Solid {
    /// `shape` drawn with `material` as it is.
    pub fn new(shape: ShapeId, material: MaterialId) -> Solid {
        Solid {
            shape,
            material,
            over: Override::default(),
        }
    }

    /// Draws with this base colour and alpha in place of the material's.
    pub fn base(mut self, base: [f32; 4]) -> Solid {
        self.over.base = Some(base);
        self
    }
}

/// The sun: parallel light from one direction. One a world.
#[derive(Clone, Debug, PartialEq)]
pub struct Sun {
    /// The direction its light travels, from the sun into the scene.
    pub direction: Vec3,
    /// Linear, multiplying the illuminance: white is `[1.0; 3]`.
    pub colour: [f32; 3],
    /// On a surface facing it, in lux.
    pub illuminance: f32,
    /// Whether it casts shadows. Accepted, and nothing casts one until the sun's
    /// cascades exist (LLP 1183.007 L3).
    pub shadows: bool,
}

impl Sun {
    /// White light travelling along `direction`, of `illuminance` lux, casting no
    /// shadow.
    pub fn new(direction: Vec3, illuminance: f32) -> Sun {
        Sun {
            direction,
            colour: [1.0; 3],
            illuminance,
            shadows: false,
        }
    }

    pub fn colour(mut self, colour: [f32; 3]) -> Sun {
        self.colour = colour;
        self
    }

    pub fn shadows(mut self, shadows: bool) -> Sun {
        self.shadows = shadows;
        self
    }
}

/// A second parallel light, which never casts a shadow. One a world.
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    /// The direction its light travels.
    pub direction: Vec3,
    pub colour: [f32; 3],
    /// In lux.
    pub illuminance: f32,
}

impl Fill {
    pub fn new(direction: Vec3, illuminance: f32) -> Fill {
        Fill {
            direction,
            colour: [1.0; 3],
            illuminance,
        }
    }
}

/// Fog by distance and by height: its density at `base` height, falling by
/// `falloff` each metre above it. Its colour is the horizon's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fog {
    /// Extinction at the base height, a metre.
    pub density: f32,
    /// How fast density falls with height, a metre; zero fogs by distance alone.
    pub falloff: f32,
    /// The height, in metres, at which density is `density`.
    pub base: f32,
}

/// The sky and what it lights: one a world. Colours are luminances in candela a
/// square metre, linear.
#[derive(Clone, Debug, PartialEq)]
pub struct Environment {
    /// The sky straight up.
    pub zenith: [f32; 3],
    /// The sky at the horizon, and the fog's colour.
    pub horizon: [f32; 3],
    /// Below the horizon.
    pub ground: [f32; 3],
    /// The sun disc's angular radius in radians, drawn where the [`Sun`] is; zero
    /// draws none.
    pub sun_disc: f32,
    /// Scales the light the sky and the ground give surfaces: one is what they
    /// show.
    pub ambient: f32,
    pub fog: Fog,
}

impl Environment {
    /// A clear day: a blue zenith, a pale horizon, a warm ground, the sun's own
    /// disc and a light haze.
    pub fn day() -> Environment {
        Environment {
            zenith: [2200.0, 3800.0, 7000.0],
            horizon: [6500.0, 7500.0, 8500.0],
            ground: [2600.0, 2400.0, 2100.0],
            sun_disc: 0.0047,
            ambient: 1.0,
            fog: Fog {
                density: 0.0005,
                falloff: 0.02,
                base: 0.0,
            },
        }
    }
}

components! {
    looks: [Solid, Sun, Fill, Environment],
}
