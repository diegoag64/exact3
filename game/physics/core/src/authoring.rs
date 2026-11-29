use crate::{CcdMode, Material, MotionKind, ShapeRef};
use exact_game_collide::Collider;
use exact_game_core::Entity;
use exact_game_math::{Pose, Vec3};

pub use exact_game_collide::Shape;

/// The motion of a rigid root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Motion {
    Static = MotionKind::STATIC,
    Kinematic = MotionKind::KINEMATIC,
    Dynamic = MotionKind::DYNAMIC,
}

/// Density applies to the solid parts of an assembly. Explicit properties
/// provide inverse mass and inverse inertia, including locked rotation axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BodyMass<M> {
    Density(f32),
    Explicit(M),
}

/// A primitive or a reference to a convex or terrain record in the shape table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShapeSource {
    Primitive(Shape),
    Sealed(ShapeRef),
}

impl ShapeSource {
    pub const fn convex(ordinal: u32) -> Self {
        Self::Sealed(ShapeRef {
            table_kind: 1,
            ordinal,
        })
    }

    pub const fn terrain(ordinal: u32) -> Self {
        Self::Sealed(ShapeRef {
            table_kind: 2,
            ordinal,
        })
    }
}

impl From<Shape> for ShapeSource {
    fn from(shape: Shape) -> Self {
        Self::Primitive(shape)
    }
}

impl From<ShapeRef> for ShapeSource {
    fn from(reference: ShapeRef) -> Self {
        Self::Sealed(reference)
    }
}

/// A shape's placement and collision rules in its rigid root's frame. Its
/// fields are public: set `pose`, `layers`, `touches` and `sensor` after
/// [`BodyShape::new`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyShape {
    pub source: ShapeSource,
    pub pose: Pose,
    pub layers: u32,
    pub touches: u32,
    pub sensor: bool,
}

impl BodyShape {
    pub fn new(source: impl Into<ShapeSource>) -> Self {
        let collider = Collider::new(Shape::Sphere { radius: 1. });
        Self {
            source: source.into(),
            pose: Pose::IDENTITY,
            layers: collider.on,
            touches: collider.touches,
            sensor: false,
        }
    }

    #[doc(hidden)]
    pub fn rows(self) -> (Collider, Option<ShapeRef>) {
        let (shape, reference) = match self.source {
            ShapeSource::Primitive(shape) => (shape, None),
            ShapeSource::Sealed(reference) => (Shape::Sphere { radius: 1. }, Some(reference)),
        };
        (
            Collider {
                shape,
                offset: Vec3::ZERO,
                on: self.layers,
                touches: self.touches,
                sensor: self.sensor,
            },
            reference,
        )
    }
}

/// Initial state and coefficients for a rigid root. Its fields are public: set
/// them after [`BodyDefinition::new`] (`def.swept = true`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyDefinition<V, A, M> {
    pub motion: Motion,
    pub pose: Pose,
    pub linear_velocity: V,
    pub angular_velocity: A,
    pub sleep_allowed: bool,
    pub gravity_scale: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub swept: bool,
    pub material: Material,
    pub mass: BodyMass<M>,
}

impl<V: Default, A: Default, M> BodyDefinition<V, A, M> {
    pub fn new(motion: Motion, pose: Pose) -> Self {
        Self {
            motion,
            pose,
            linear_velocity: V::default(),
            angular_velocity: A::default(),
            sleep_allowed: true,
            gravity_scale: 1.,
            linear_damping: 0.,
            angular_damping: 0.,
            swept: false,
            material: Material {
                friction: 0.5,
                restitution: 0.,
            },
            mass: BodyMass::Density(1.),
        }
    }

    #[doc(hidden)]
    pub fn ccd_mode(&self) -> u8 {
        if self.swept {
            CcdMode::SWEPT
        } else {
            CcdMode::SPECULATIVE
        }
    }
}

/// The bit of a rigid row's CCD byte that keeps its body awake. An earlier
/// reader refused every CCD byte above one, so no row it admitted carries it.
#[doc(hidden)]
pub const NO_SLEEP: u8 = 0x80;

/// A distance joint between two rigid roots, for `spawn_joint`.
///
/// Each anchor is in its endpoint's frame. A `rest_length` of zero pins the
/// anchors together. A `hertz` of zero holds the length rigidly; a positive one,
/// up to a quarter of the substep rate, makes a spring damped by
/// `damping_ratio`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointDefinition<V> {
    pub endpoints: [Entity; 2],
    pub anchors: [V; 2],
    pub rest_length: f32,
    pub hertz: f32,
    pub damping_ratio: f32,
}

impl<V: Default> JointDefinition<V> {
    /// Pins the two roots' origins together, rigidly.
    pub fn pin(a: Entity, b: Entity) -> Self {
        Self::distance(a, b, 0.0)
    }

    /// Holds the two roots' origins `rest_length` apart, rigidly.
    pub fn distance(a: Entity, b: Entity, rest_length: f32) -> Self {
        Self {
            endpoints: [a, b],
            anchors: [V::default(), V::default()],
            rest_length,
            hertz: 0.0,
            damping_ratio: 1.0,
        }
    }
}

/// One tick of kinematic motion, in world coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prescription<V, A> {
    Pose(Pose),
    Velocity { linear: V, angular: A },
}

/// A prescribed mover gave this dynamic root a positive normal impulse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct KinematicPush {
    pub mover: crate::EntityKey,
    pub body: crate::EntityKey,
}
