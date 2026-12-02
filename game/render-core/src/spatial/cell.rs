//! A cell covers every pose that can keep its record there until the next edit.
use super::geometry::{finite, largest, map, morton, world, Box3, OVERFLOW};
use exact_game_core::math::{Pose, Quat, Vec3};

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn of(c: Vec3) -> Option<Self> {
        if c.x != 0. && c.y == 0. && c.z == 0. {
            Some(Self::X)
        } else if c.y != 0. && c.x == 0. && c.z == 0. {
            Some(Self::Y)
        } else if c.z != 0. && c.x == 0. && c.y == 0. {
            Some(Self::Z)
        } else {
            None
        }
    }

    fn fixed(self, q: Quat) -> bool {
        match self {
            Self::X => q.y == 0. && q.z == 0.,
            Self::Y => q.x == 0. && q.z == 0.,
            Self::Z => q.x == 0. && q.y == 0.,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Cell {
    limits: Box3,
    scale: Vec3,
    axis: Option<Axis>,
    fixed: bool,
}

impl Cell {
    pub fn contains(self, p: &Pose) -> bool {
        let t = p.translation;
        p.scale == self.scale
            && t.x >= self.limits.lo.x
            && t.x < self.limits.hi.x
            && t.y >= self.limits.lo.y
            && t.y < self.limits.hi.y
            && t.z >= self.limits.lo.z
            && t.z < self.limits.hi.z
            && self.axis.is_none_or(|axis| {
                axis.fixed(p.rotation) == self.fixed
                    && p.rotation.x.is_finite()
                    && p.rotation.y.is_finite()
                    && p.rotation.z.is_finite()
                    && p.rotation.w.is_finite()
            })
    }
}

fn grid(p: Vec3, width: f32) -> Box3 {
    let n = map(p / width, f32::floor);
    Box3 {
        lo: n * width,
        hi: (n + Vec3::ONE) * width,
    }
}

fn padded(b: Box3, r: f32, magnitude: f32) -> Option<Box3> {
    let m = magnitude.max(largest(b.lo)).max(largest(b.hi));
    let half = Vec3::splat(r * 1.0001 + 0.0001 + m * 0.000002);
    let b = Box3 {
        lo: b.lo - half,
        hi: b.hi + half,
    };
    b.valid().then_some(b)
}

fn anchor(b: Box3, p: Pose) -> (Option<Axis>, bool, Vec3) {
    let centre = b.lo * 0.5 + b.hi * 0.5;
    let axis = Axis::of(centre);
    let fixed = axis.is_some_and(|a| a.fixed(p.rotation));
    (axis, fixed, if fixed { centre } else { Vec3::ZERO })
}

pub(crate) struct Placement {
    pub code: u32,
    pub cell: Option<Cell>,
    pub bounds: Option<Box3>,
    pub settle: bool,
}

impl Placement {
    pub fn kept() -> Self {
        Self {
            code: OVERFLOW,
            cell: None,
            bounds: None,
            settle: false,
        }
    }
}

pub(crate) struct Grid {
    pub width: f32,
    #[cfg(debug_assertions)]
    pub radii: std::cell::Cell<u64>,
}

impl Grid {
    pub fn new(width: f32) -> Self {
        Self {
            width,
            #[cfg(debug_assertions)]
            radii: Default::default(),
        }
    }
    fn radius(&self, b: Box3, origin: Vec3, scale: Vec3) -> f32 {
        #[cfg(debug_assertions)]
        self.radii.set(self.radii.get() + 1);
        let a = b.lo - origin;
        let z = b.hi - origin;
        (Vec3::new(
            a.x.abs().max(z.x.abs()),
            a.y.abs().max(z.y.abs()),
            a.z.abs().max(z.z.abs()),
        ) * scale)
            .length()
    }

    pub(crate) fn key(&self, b: Box3, p: Pose) -> u32 {
        if !b.valid() || !finite(p.scale) || !p.rotation.dot(p.rotation).is_finite() {
            return OVERFLOW;
        }
        let (_, _, origin) = anchor(b, p);
        morton(
            p.translation + origin * p.scale,
            self.radius(b, origin, p.scale),
            self.width,
        )
    }

    pub(crate) fn place(&self, b: Box3, pair: (Pose, Pose)) -> Placement {
        let width = self.width;
        let (a, z) = pair;
        let code = self.key(b, z);
        if code == OVERFLOW {
            return Placement {
                code,
                cell: None,
                bounds: world(b, pair),
                settle: a != z,
            };
        }
        let (axis, fixed, origin) = anchor(b, z);
        let offset = origin * z.scale;
        let end = grid(z.translation + offset, width);
        let limits = Box3 {
            lo: end.lo - offset,
            hi: end.hi - offset,
        };
        let cell = Cell {
            limits,
            scale: z.scale,
            axis,
            fixed,
        };
        let settle = !cell.contains(&a);
        let mut bounds = end;
        let mut r = self.radius(b, origin, z.scale);
        let magnitude = largest(a.translation)
            .max(largest(z.translation))
            .max(largest(offset));
        if settle {
            if !finite(a.translation) || !finite(a.scale) || !a.rotation.dot(a.rotation).is_finite()
            {
                return Placement {
                    code,
                    cell: Some(cell),
                    bounds: None,
                    settle,
                };
            }
            // Both endpoint rotations about the same axis also fix it throughout nlerp.
            // Across a change of axis the translation remains affine at every phase.
            let common = !fixed || axis.is_some_and(|k| k.fixed(a.rotation));
            let pivot = if common { origin } else { Vec3::ZERO };
            if !common {
                bounds = limits;
            }
            let old = a.translation + pivot * a.scale;
            bounds.union(grid(old, width));
            // A producer may snap to the new scale at both endpoints.
            bounds.union(grid(a.translation + pivot * z.scale, width));
            r = self
                .radius(b, pivot, a.scale)
                .max(self.radius(b, pivot, z.scale));
        }
        Placement {
            code,
            cell: Some(cell),
            bounds: padded(bounds, r, magnitude),
            settle,
        }
    }
}
