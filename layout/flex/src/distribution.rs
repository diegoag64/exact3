//! CSS §9.7. Round and item cursors survive a budget boundary.
use crate::geometry::{U, ZERO};
use exact_layout_unit::FlexItem;
pub(crate) const ONE: i128 = 1 << 43;
pub(crate) fn factor(v: f32) -> i128 {
    if v > 0. {
        (f64::from(v.clamp(1. / 1048576., 1048576.)) * ONE as f64) as i128
    } else {
        0
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub css: FlexItem,
    pub size: U,
    frozen: bool,
    weight: i128,
    violation: i128,
}

impl Target {
    pub fn new(css: FlexItem) -> Self {
        Self {
            size: css.base,
            css,
            frozen: false,
            weight: 0,
            violation: 0,
        }
    }
    pub fn hypothetical(&self) -> U {
        self.css.base.min(self.css.max).max(self.css.min).max(ZERO)
    }
}

// A scaled shrink weight includes the base length. Divide wide products
// one bit at a time, keeping the remainder bounded by the weight sum.
fn rounded_share(total: i128, weight: i128, sum: i128) -> i128 {
    let magnitude = total.abs();
    let (quotient, remainder) = if let Some(product) = magnitude.checked_mul(weight) {
        (product / sum, product % sum)
    } else {
        let mut quotient = 0;
        let mut remainder = 0;
        for bit in (0..128 - magnitude.leading_zeros()).rev() {
            let next = remainder * 2 + ((magnitude >> bit) & 1) * weight;
            quotient = quotient * 2 + next / sum;
            remainder = next % sum;
        }
        (quotient, remainder)
    };
    total.signum() * (quotient + i128::from(remainder >= sum - remainder))
}

/// Shares run from the last CSS item to the first. Rounding each share
/// also reduces the space left for the next item (CSS Flexbox 1 §9.7).
#[derive(Default)]
pub(crate) struct PhaseShares {
    remaining: i128,
    weights: i128,
}

impl PhaseShares {
    pub fn new(remaining: i128, weights: i128) -> Self {
        Self { remaining, weights }
    }

    pub fn next(&mut self, weight: i128) -> i128 {
        if weight == 0 {
            return 0;
        }
        let share = rounded_share(self.remaining, weight, self.weights);
        self.remaining -= share;
        self.weights -= weight;
        share
    }
}

#[derive(Clone, Copy)]
enum Pass {
    Initial,
    Weights,
    Shares,
    Freeze,
}

pub(crate) struct Resolution {
    index: usize,
    pass: Pass,
    growing: bool,
    capacity: i64,
    initial: i128,
    free: i128,
    factors: i128,
    weights: i128,
    violations: i128,
    active: usize,
    shares: PhaseShares,
}

impl Resolution {
    pub fn new(capacity: i64, growing: bool) -> Self {
        Self {
            index: 0,
            pass: Pass::Initial,
            capacity,
            growing,
            initial: i128::from(capacity),
            free: 0,
            factors: 0,
            weights: 0,
            violations: 0,
            active: 0,
            shares: PhaseShares::default(),
        }
    }
    fn round(&mut self) {
        self.pass = Pass::Weights;
        self.index = 0;
        self.weights = 0;
        self.free = self.capacity.into();
        self.factors = 0;
        self.violations = 0;
        self.active = 0;
    }
    /// One item, or one round boundary. No input-sized atomic distribution.
    pub fn step(&mut self, items: &mut [Target]) -> bool {
        if self.index == items.len() {
            self.index = 0;
            match self.pass {
                Pass::Initial => self.round(),
                Pass::Weights => {
                    if self.active == 0 {
                        return true;
                    }
                    if self.factors < ONE
                        && (self.initial * self.factors).abs() < self.free.abs() * ONE
                    {
                        self.free = self.initial * self.factors / ONE;
                    }
                    self.shares = PhaseShares::new(self.free, self.weights);
                    self.pass = Pass::Shares;
                }
                Pass::Shares if self.violations == 0 => return true,
                Pass::Shares => self.pass = Pass::Freeze,
                Pass::Freeze => self.round(),
            }
            return false;
        }
        let index = if matches!(self.pass, Pass::Shares) {
            items.len() - self.index - 1
        } else {
            self.index
        };
        let t = &mut items[index];
        self.index += 1;
        let base = i128::from(t.css.base.raw());
        let weight = factor(if self.growing {
            t.css.grow
        } else {
            t.css.shrink
        });
        match self.pass {
            Pass::Initial => {
                let hyp = t.hypothetical();
                t.frozen = weight == 0
                    || if self.growing {
                        t.css.base > hyp
                    } else {
                        t.css.base < hyp
                    };
                t.size = if t.frozen { hyp } else { t.css.base };
                self.initial -= i128::from(t.size.raw());
            }
            Pass::Weights => {
                self.free -= if t.frozen {
                    i128::from(t.size.raw())
                } else {
                    base
                };
                if !t.frozen {
                    self.active += 1;
                    self.factors += weight;
                    t.weight = if self.growing {
                        weight
                    } else {
                        weight * base.max(0)
                    };
                    self.weights += t.weight;
                }
            }
            Pass::Shares if !t.frozen => {
                let raw = base + self.shares.next(t.weight);
                let clamped = raw
                    .min(t.css.max.raw().into())
                    .max(t.css.min.raw().into())
                    .max(0);
                t.size = U::from_raw(clamped as i32);
                t.violation = clamped - raw;
                self.violations += t.violation;
            }
            Pass::Freeze if !t.frozen => {
                t.frozen = t.violation.signum() == self.violations.signum()
            }
            _ => (),
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // A batch rendition of the captured flex rule. The integer solver
    // must agree across suspension points and when the weight product is wide.
    fn reference(capacity: U, items: &[FlexItem]) -> Vec<U> {
        let clamp = |i: usize, raw: f64| {
            raw.min(f64::from(items[i].max.raw()))
                .max(f64::from(items[i].min.raw()))
                .max(0.)
        };
        let base: Vec<_> = items.iter().map(|i| f64::from(i.base.raw())).collect();
        let hypothetical: Vec<_> = base.iter().enumerate().map(|(i, &n)| clamp(i, n)).collect();
        let capacity = f64::from(capacity.raw());
        let growing = hypothetical.iter().sum::<f64>() < capacity;
        let factors: Vec<_> = items
            .iter()
            .map(|i| f64::from(if growing { i.grow } else { i.shrink }))
            .collect();
        let mut frozen: Vec<_> = (0..items.len())
            .map(|i| {
                factors[i] == 0.
                    || if growing {
                        base[i] > hypothetical[i]
                    } else {
                        base[i] < hypothetical[i]
                    }
            })
            .collect();
        let mut sizes = hypothetical.clone();
        let free = |sizes: &[f64], frozen: &[bool]| {
            capacity
                - (0..items.len())
                    .map(|i| if frozen[i] { sizes[i] } else { base[i] })
                    .sum::<f64>()
        };
        let initial = free(&sizes, &frozen);
        loop {
            let active: Vec<_> = (0..items.len()).filter(|&i| !frozen[i]).collect();
            let sum = active.iter().map(|&i| factors[i]).sum::<f64>();
            let mut remaining = free(&sizes, &frozen);
            if sum < 1. {
                let limited = (initial * sum).trunc();
                if limited.abs() < remaining.abs() {
                    remaining = limited;
                }
            }
            let weight = |i| factors[i] * if growing { 1. } else { f64::max(base[i], 0.) };
            let mut total = active.iter().map(|&i| weight(i)).sum::<f64>();
            let mut violations = Vec::new();
            for i in active.into_iter().rev() {
                let weight = weight(i);
                let share = if weight == 0. {
                    0.
                } else {
                    (remaining * (weight / total)).round()
                };
                remaining -= share;
                total -= weight;
                let desired = base[i] + share;
                sizes[i] = clamp(i, desired);
                violations.push((i, sizes[i] - desired));
            }
            let violation = violations.iter().map(|(_, v)| *v).sum::<f64>();
            if violation == 0. {
                break;
            }
            for (i, v) in violations {
                frozen[i] = v != 0. && v.signum() == violation.signum();
            }
        }
        sizes.into_iter().map(|n| U::from_raw(n as i32)).collect()
    }

    #[test]
    fn resumable_rounds_match_the_batch_rule() {
        let mut state = 139u64;
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 32) as u32
        };
        let factors = [0., 0.25, 0.75, 1., 2.3, 1.0 / 1048576., 1048576.];
        for case in 0..400 {
            let count = 1 + (next() % 70) as usize;
            let mut items = Vec::new();
            for _ in 0..count {
                let base = U::from_raw((next() % (1 << 28)) as i32 - (1 << 18));
                let min = U::from_raw((next() % (1 << 20)) as i32);
                let max = U::from_raw((next() % (1 << 29)) as i32);
                items.push(FlexItem {
                    base,
                    min,
                    max,
                    grow: factors[next() as usize % factors.len()],
                    shrink: factors[next() as usize % factors.len()],
                });
            }
            let cap = U::from_raw((next() >> 1) as i32);
            let expected = reference(cap, &items);
            let mut targets: Vec<_> = items.into_iter().map(Target::new).collect();
            let hyp = targets
                .iter()
                .map(|t| i64::from(t.hypothetical().raw()))
                .sum::<i64>();
            let mut resolution = Resolution::new(cap.raw().into(), hyp < i64::from(cap.raw()));
            while !resolution.step(&mut targets) {}
            assert_eq!(
                targets.iter().map(|t| t.size).collect::<Vec<_>>(),
                expected,
                "case {case}"
            );
        }
    }
}
