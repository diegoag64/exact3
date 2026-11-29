//! A torque-free drift carries the momentum after the last impulse. The pose
//! follows one Cayley rotation so sweep samples and the accepted endpoint
//! lie on the same arc, including when an impact cuts the arc short.
use super::*;
use exact_game_physics_core::wide::Point;

#[derive(Clone, Copy, Default)]
pub(super) struct Turn {
    pub rate: V,
    momentum: Option<Point>,
}

type Tensor = [Point; 3];

fn product(t: Tensor, v: Point) -> Point {
    Point(t.map(|row| row.dot(v)))
}

// Rotate by the unit representative of the stored quaternion. Applying R and
// its transpose in succession must not stretch a thin body's momentum.
fn rotate(q: Quat, v: Point) -> Point {
    let u = Point([q.x, q.y, q.z].map(f64::from));
    let s = f64::from(q.w);
    let t = u.cross(v);
    v + (t * s + u.cross(t)) * (2. / (s * s + u.dot(u)))
}

fn tensor([x, y, z, a, b, c]: Mat3Sym) -> Tensor {
    [[x, a, b], [a, y, c], [b, c, z]].map(|r| Point(r.map(f64::from)))
}

fn cofactors([x, y, z]: Tensor) -> Tensor {
    [y.cross(z), z.cross(x), x.cross(y)]
}

fn isotropic([x, y, z, a, b, c]: Mat3Sym) -> bool {
    // The axial and transverse formulas for one sphere can round apart.
    // For a diagonal tensor this spread bounds relative momentum drift at
    // *every* orientation when the body turns about a fixed world spin.
    let low = x.min(y).min(z);
    a == 0. && b == 0. && c == 0. && x.max(y).max(z) - low <= (2. * f32::EPSILON) * low
}

fn row_norm(a: Tensor) -> f64 {
    a.into_iter()
        .map(|row| row.0.into_iter().map(f64::abs).sum::<f64>())
        .fold(0., f64::max)
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Axes {
    Free,
    Steady,
    #[default]
    Singular,
}

impl Axes {
    pub fn of(i: Mat3Sym) -> Self {
        let [x, y, z, a, b, c] = i;
        // Below binary32 precision in reciprocal condition number, solving for
        // momentum amplifies the rounding of a saved spin. Soft locks preserve
        // the declared spin. Null axes require projection.
        let (small, large) = if [a, b, c] == [0.; 3] {
            (f64::from(x.min(y).min(z)), f64::from(x.max(y).max(z)))
        } else {
            let t = tensor(i);
            let adj = cofactors(t);
            (t[0].dot(adj[0]).abs(), row_norm(t) * row_norm(adj))
        };
        if small == 0. {
            Self::Singular
        } else if small <= f64::from(f32::EPSILON) * large || isotropic(i) {
            Self::Steady
        } else {
            Self::Free
        }
    }
}

struct FreeSpin {
    a: Tensor,
    w: Point,
    m: Point,
    momentum: Point,
}

impl FreeSpin {
    fn of(body: &Body) -> Option<Self> {
        if body.axes != Axes::Free || body.spin == V::ZERO {
            return None;
        }
        let a = tensor(body.mass.inv_inertia);
        let w = rotate(body.rot.inverse(), body.spin.into());
        let held = body.momentum.and_then(|l| {
            let m = rotate(body.rot.inverse(), l);
            (rotate(body.rot, product(a, m)).to_vec() == body.spin).then_some((m, l))
        });
        let (m, momentum) = held.unwrap_or_else(|| {
            let adj = cofactors(a);
            let m = product(adj, w) / a[0].dot(adj[0]);
            (m, rotate(body.rot, m))
        });
        (m.cross(w) != Point::ZERO).then_some(Self { a, w, m, momentum })
    }
}

// Twice the energy times an upper bound on the largest inverse moment
// bounds the squared speed throughout a free arc.
pub(super) fn speed_bound(body: &Body) -> f32 {
    match FreeSpin::of(body) {
        Some(free) => (free.w.dot(free.m) * row_norm(free.a)).sqrt() as f32,
        None => body.spin.length(),
    }
}

impl Turn {
    pub fn straight(rate: V) -> Self {
        Self {
            rate,
            momentum: None,
        }
    }

    pub fn new(body: &Body, h: f32) -> Self {
        if h == 0. {
            return Self::straight(body.spin);
        }
        let Some(FreeSpin { a, w, m, momentum }) = FreeSpin::of(body) else {
            return Self::straight(body.spin);
        };
        // In the body frame the midpoint u satisfies
        // u - m = (h/2) u × A u. The Cayley rotation about A u then carries
        // m to 2u - m in the new frame, preserving both |m| and m·A m.
        let half = 0.5 * f64::from(h);
        let mut u = m;
        let mut rate = m * (m.dot(w) / m.dot(m));
        for _ in 0..5 {
            let mid = product(a, u);
            let residual = (m - u) + u.cross(mid) * half;
            if residual.length_squared() <= 1e-26 * m.length_squared() {
                rate = mid;
                break;
            }
            let columns = [V::X, V::Y, V::Z].map(Point::from);
            let jac = std::array::from_fn(|i| {
                columns[i] - (columns[i].cross(mid) + u.cross(a[i])) * half
            });
            let cof = cofactors(jac);
            u = u + product(cof, residual) / jac[0].dot(cof[0]);
        }
        // When a very large turn cannot resolve the midpoint, rotation about
        // momentum itself preserves both invariants and bounds the work.
        Self {
            rate: rotate(body.rot, rate).to_vec(),
            momentum: Some(momentum),
        }
    }

    pub fn finish(self, body: &mut Body) {
        body.momentum = self.momentum;
        if let Some(l) = self.momentum {
            let m = rotate(body.rot.inverse(), l);
            body.spin = rotate(body.rot, product(tensor(body.mass.inv_inertia), m)).to_vec();
        }
    }
}

#[cfg(test)]
#[path = "../tests/architecture/free.rs"]
mod family;

#[test]
fn seeded_constant_spin_fails_the_torque_free_family() {
    let (momentum, returns) = family::read_family(1000, |w| {
        w.capability_mut::<Physics3D>()
            .state
            .2
            .ccd
            .constant_spin_seed = true;
    })
    .unwrap_err();
    assert!((0.37..0.38).contains(&momentum), "{momentum}");
    assert_eq!(returns, 0);
}
