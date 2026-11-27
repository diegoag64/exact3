// HTML §4.12.5.1.10: evaluate in paint space, interpolate before premultiplying.
use exact_canvas::geom::Matrix;
use exact_gpu_painter::{Allowance, Exhausted, Shade};
use std::{collections::BTreeMap, sync::Arc};

/// Points charged for one stop held in a snapshot: its offset and colour.
pub(crate) const STOP_POINTS: usize = 3;

pub(crate) type Rgba = [f32; 4];
type Stop = (f64, Rgba);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    Linear { from: [f64; 2], to: [f64; 2] },
    Radial { from: [f64; 3], to: [f64; 3] },
    Conic { angle: f64, center: [f64; 2] },
}

#[derive(Debug)]
pub(crate) struct Definition {
    kind: Kind,
    stops: BTreeMap<u64, Vec<Rgba>>,
    count: usize,
    snapshot: Option<Arc<[Stop]>>,
}

impl Definition {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            stops: BTreeMap::new(),
            count: 0,
            snapshot: None,
        }
    }
    /// Add a stop; the key it returns removes it again.
    pub fn add(&mut self, offset: f64, rgba: Rgba) -> u64 {
        // Valid nonnegative offsets have the same order as their bits.
        let key = (offset + 0.).to_bits();
        self.stops.entry(key).or_default().push(rgba);
        self.count += 1;
        self.snapshot = None;
        key
    }
    /// Remove the stop most recently added at `key`.
    pub fn remove(&mut self, key: u64) {
        if let Some(colors) = self.stops.get_mut(&key) {
            colors.pop();
            self.count -= 1;
            if colors.is_empty() {
                self.stops.remove(&key);
            }
        }
        self.snapshot = None;
    }
    #[cfg(test)]
    pub fn stops(&self) -> usize {
        self.count
    }
    /// Share the current stop revision with a draw, materializing it once,
    /// charged to `left` before it is allocated.
    pub fn paint(
        &mut self,
        inverse: Matrix,
        alpha: f32,
        left: &mut Allowance,
    ) -> Result<Gradient, Exhausted> {
        if self.snapshot.is_none() {
            left.take(self.count.checked_mul(STOP_POINTS).ok_or(Exhausted)?)?;
            self.snapshot = Some(
                self.stops
                    .iter()
                    .flat_map(|(&at, colors)| {
                        colors.iter().map(move |&color| (f64::from_bits(at), color))
                    })
                    .collect(),
            );
        }
        Ok(Gradient {
            kind: self.kind,
            inverse,
            stops: Arc::clone(self.snapshot.as_ref().expect("materialized above")),
            alpha,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Gradient {
    kind: Kind,
    inverse: Matrix,
    stops: Arc<[Stop]>,
    alpha: f32,
}

impl Shade for Gradient {
    fn sample(&self, x: u32, y: u32) -> Rgba {
        let (px, py) = self.inverse.apply(f64::from(x) + 0.5, f64::from(y) + 0.5);
        let Some(t) = self.kind.offset(px, py) else {
            return [0.; 4];
        };
        let Some(&first) = self.stops.first() else {
            return [0.; 4];
        };
        let upper = self.stops.partition_point(|&(at, _)| at <= t);
        let rgba = match (self.stops.get(upper.wrapping_sub(1)), self.stops.get(upper)) {
            (None, _) => first.1,
            (Some(&(_, a)), None) => a,
            (Some(&(a_at, a)), Some(&(b_at, b))) => {
                let frac = ((t - a_at) / (b_at - a_at)) as f32;
                std::array::from_fn(|i| a[i] * (1. - frac) + b[i] * frac)
            }
        };
        let [r, g, b, a] = rgba;
        let a = a * self.alpha;
        [r * a, g * a, b * a, a]
    }
}

impl Kind {
    fn offset(self, x: f64, y: f64) -> Option<f64> {
        let t = match self {
            Self::Linear {
                from: [x0, y0],
                to: [x1, y1],
            } => {
                let (dx, dy) = (x1 - x0, y1 - y0);
                ((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy)
            }
            Self::Conic {
                angle,
                center: [cx, cy],
            } => {
                let turn = std::f64::consts::TAU;
                ((y - cy).atan2(x - cx) - angle.rem_euclid(turn)).rem_euclid(turn) / turn
            }
            Self::Radial {
                from: [x0, y0, r0],
                to: [x1, y1, r1],
            } => {
                let (dx, dy, dr) = (x1 - x0, y1 - y0, r1 - r0);
                let (x, y) = (x - x0, y - y0);
                let a = dx * dx + dy * dy - dr * dr;
                let b = -2. * (x * dx + y * dy + r0 * dr);
                let c = x * x + y * y - r0 * r0;
                let roots = if a == 0. {
                    [-c / b, f64::NAN]
                } else {
                    let d = (b * b - 4. * a * c).sqrt();
                    let q = -0.5 * (b + d.copysign(b));
                    if q == 0. { [0., 0.] } else { [q / a, c / q] }
                };
                // Later positive-radius circles cover earlier ones.
                roots
                    .into_iter()
                    .filter(|t| t.is_finite() && r0 + dr * t > 0.)
                    .max_by(f64::total_cmp)?
            }
        };
        t.is_finite().then_some(t)
    }
}

#[cfg(test)]
#[path = "gradient_tests.rs"]
mod tests;
