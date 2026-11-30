//! A spring anchored at a tick and evaluated in closed form.

use crate::clip::ClipError;
use crate::{refusal as no, seeded, Seeded, UNSEEDED};
use core::f64::consts::TAU;
use exact_game_core::math::{exp, sin_cos};
use exact_game_core::{Data, Tick};

/// A damped spring: a value moving to a target from a start tick and phase, with
/// the value and velocity (a second) it had there. It is evaluated in closed form
/// at any tick and phase, under-, critically or over-damped, so its value at a tick
/// does not depend on which ticks were sampled. Stiffness, damping and mass are in
/// seconds.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "clips.Spring")]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub start: Tick,
    pub phase: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

/// The series of `sin(y)/y` (even powers) and of `(1 − e^−y)/y`, below a half.
fn series(y: f64, alternate: bool) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for n in 1..13u32 {
        term *= match alternate {
            true => -y / f64::from(n + 1),
            false if n % 2 == 0 => -y * y / f64::from(n * (n + 1)),
            false => continue,
        };
        sum += term;
    }
    sum
}

/// `e^x`, by the math crate, for an `x` at most zero.
fn decay(x: f64) -> f64 {
    f64::from(exp(x.max(-200.0) as f32))
}

/// The most turns a tick an under-damped spring makes: below it an `f64` holds the
/// fraction of a turn a tick makes to 2^-25.
const TURNS: f64 = (1u64 << 28) as f64;

/// `x` less its integer part below it: in `0..1`, exactly, for any finite `f64`.
fn fract(x: f64) -> f64 {
    if x.abs() >= (1u64 << 52) as f64 {
        return 0.0;
    }
    let f = x - (x as i64) as f64;
    if f < 0.0 {
        f + 1.0
    } else {
        f
    }
}

/// The fraction of a turn, in `0..1`, that `q` turns a tick (above zero, below
/// [`TURNS`]) make in `whole` ticks and `part` of one. Over the whole ticks it is exact:
/// `q` is an integer over a power of two, whose product with `whole` is reduced in a
/// `u128`, so it holds for every tick a `u64` counts.
fn turned(q: f64, whole: u64, part: f64) -> f64 {
    let bits = q.to_bits();
    let (exponent, mantissa) = ((bits >> 52) as i32, bits & ((1 << 52) - 1));
    let (mantissa, shift) = match exponent {
        0 => (mantissa, 1074),
        e => (mantissa | 1 << 52, 1075 - e),
    };
    let whole = match shift < 128 {
        true => {
            let product = u128::from(mantissa) * u128::from(whole);
            (product & ((1 << shift) - 1)) as f64 / (1u128 << shift) as f64
        }
        // Less than 2^-11 of a turn: the product rounded once.
        false => q * whole as f64,
    };
    fract(whole + fract(q * part))
}

impl Spring {
    /// A spring at rest at `value`.
    pub fn new(value: f32, stiffness: f32, damping: f32, mass: f32) -> Spring {
        Spring {
            value,
            velocity: 0.0,
            target: value,
            start: Tick(0),
            phase: 0.0,
            stiffness,
            damping,
            mass,
        }
    }

    /// `k/m`, `a = c/2m` and the discriminant `(a − ω0)(a + ω0)` of `ω0 = √(k/m)`, in
    /// `f64`: neither overflows nor underflows for any `f32` parameters.
    fn rates(&self) -> (f64, f64, f64) {
        let (k, c, m) = (self.stiffness, self.damping, self.mass);
        let (k, c, m) = (f64::from(k), f64::from(c), f64::from(m));
        let (w2, a) = (k / m, c / (2.0 * m));
        let w0 = w2.sqrt();
        (w2, a, (a - w0) * (a + w0))
    }

    /// Whether it can be evaluated at `hz` ticks a second: a stiffness and a mass
    /// above zero, a damping at least zero, finite numbers, and a swing and a speed an
    /// `f32` holds. Its energy never grows, so it stays within
    /// `|value − target| + |velocity|/√(k/m)` of its target and below
    /// `|velocity| + |value − target|·√(k/m)` in speed; each is refused past
    /// `f32::MAX`, naming what to lower or raise. An under-damped spring that turns
    /// 2^28 times a tick or more is refused: an `f64` would not hold what a tick turns
    /// it to an `f32`'s precision, and it would lose its phase.
    pub fn check(&self, hz: u32) -> Result<(), ClipError> {
        let (k, c, m) = (self.stiffness, self.damping, self.mass);
        let refuse = |why| Err(ClipError(no::spring(k, c, m, hz, why)));
        let state = [self.value, self.velocity, self.target, self.phase, k, c, m];
        if !state.iter().all(|x| x.is_finite()) {
            return refuse(no::spring_finite());
        }
        match () {
            _ if hz == 0 => return refuse(no::spring_rate()),
            _ if k <= 0.0 => return refuse(no::spring_stiffness()),
            _ if m <= 0.0 => return refuse(no::spring_mass()),
            _ if c < 0.0 => return refuse(no::spring_damping()),
            _ => {}
        }
        let w0 = (f64::from(k) / f64::from(m)).sqrt();
        let x0 = (f64::from(self.value) - f64::from(self.target)).abs();
        let v0 = f64::from(self.velocity).abs();
        let max = f64::from(f32::MAX);
        if f64::from(self.target).abs() + x0 + v0 / w0 > max {
            return refuse(no::spring_swing());
        }
        if v0 + x0 * w0 > max {
            return refuse(no::spring_speed());
        }
        let turns = (-self.rates().2).max(0.0).sqrt() / (TAU * f64::from(hz));
        if turns >= TURNS {
            return refuse(no::spring_turns(no::Scientific(turns)));
        }
        Ok(())
    }

    /// The value and the velocity a second at a tick and a phase, at `hz` ticks a
    /// second; at its start tick and phase and before them, its `value` and
    /// `velocity` as they are. Evaluated in `f64`: the discriminant is taken
    /// as `(a − ω0)(a + ω0)` of `a = c/2m` and `ω0 = √(k/m)`, so it neither overflows
    /// nor underflows for any `f32` parameters, and the slow root of an over-damped
    /// spring as `−ω0²/(a + β)`, so it does not cancel. Square roots are IEEE's,
    /// exact on every architecture; `exp`, `sin` and `cos` are the math crate's.
    ///
    /// # Panics
    /// When [`Spring::check`] refuses it.
    pub fn at(&self, now: Tick, phase: f32, hz: u32) -> (f32, f32) {
        self.eval(now, phase, hz, UNSEEDED)
    }

    /// [`Spring::at`] with a seed.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn at_seeded(&self, now: Tick, phase: f32, hz: u32, seeded: Seeded) -> (f32, f32) {
        self.eval(now, phase, hz, seeded)
    }

    fn eval(&self, now: Tick, phase: f32, hz: u32, seeded: Seeded) -> (f32, f32) {
        if let Err(why) = self.check(hz) {
            why.raise();
        }
        if !phase.is_finite() {
            let (k, c, m) = (self.stiffness, self.damping, self.mass);
            ClipError(no::spring(k, c, m, hz, no::spring_finite())).raise();
        }
        if now < self.start {
            return (self.value, self.velocity);
        }
        let whole = now.0 - self.start.0;
        let part = f64::from(phase) - f64::from(self.phase);
        let elapsed = whole as f64 + part;
        // At its anchor and before it the spring is its start: no arithmetic, which a
        // target far from the value would cancel.
        if elapsed <= 0.0 {
            return (self.value, self.velocity);
        }
        let (whole, part) = if part.abs() > 1.0 && elapsed <= u64::MAX as f64 {
            let whole = elapsed as u64;
            (whole, elapsed - whole as f64)
        } else {
            (whole, part)
        };
        let t = elapsed / f64::from(hz);
        let (x0, v0) = (
            f64::from(self.value) - f64::from(self.target),
            f64::from(self.velocity),
        );
        if seeded!(seeded, SpringSteps) {
            let (k, c, m) = (self.stiffness, self.damping, self.mass);
            let (k, c, m) = (f64::from(k), f64::from(c), f64::from(m));
            let (mut x, mut v, dt) = (x0, v0, 1.0 / f64::from(hz));
            for _ in 0..(t * f64::from(hz)) as u64 {
                v -= (k * x + c * v) / m * dt;
                x += v * dt;
            }
            return ((f64::from(self.target) + x) as f32, v as f32);
        }
        let (w2, a, d) = self.rates();
        // x = e^−at (x0·C + b·S), v = e^−at (v0·C − (ω0²·x0 + a·v0)·S): C is cos ωt or
        // cosh βt, S is sin(ωt)/ω or sinh(βt)/β, and both meet the critical t at d = 0.
        let b = v0 + a * x0;
        let (ch, sh) = if d < 0.0 {
            let w = (-d).sqrt();
            let angle = match seeded!(seeded, TurnsSaturate) {
                true => {
                    let turns = (w * t / TAU + 0.5) as u64 as f64;
                    (w * t - turns * TAU) as f32
                }
                false => {
                    let turn = turned(w / (TAU * f64::from(hz)), whole, part);
                    (TAU * if turn < 0.5 { turn } else { turn - 1.0 }) as f32
                }
            };
            let (s, co) = sin_cos(angle);
            let e = decay(-a * t);
            let sinc = match w * t < 0.5 {
                true => t * series(w * t, false),
                false => f64::from(s) / w,
            };
            (e * f64::from(co), e * sinc)
        } else {
            let beta = d.sqrt();
            let (r1, r2) = (-w2 / (a + beta), -(a + beta));
            let (e1, e2) = (decay(r1 * t), decay(r2 * t));
            // e^−at·sinh(βt)/β = e^(r1·t)·(1 − e^−2βt)/2β.
            let y = 2.0 * beta * t;
            let g = match y < 0.5 {
                true => series(y, true),
                false => (1.0 - decay(-y)) / y,
            };
            ((e1 + e2) / 2.0, e1 * t * g)
        };
        let x = x0 * ch + b * sh;
        let v = v0 * ch - (w2 * x0 + a * v0) * sh;
        ((f64::from(self.target) + x) as f32, v as f32)
    }

    /// Moves the target at a tick and a phase, from the value and velocity there.
    pub fn retarget(&mut self, now: Tick, phase: f32, target: f32, hz: u32) {
        (self.value, self.velocity) = self.at(now, phase, hz);
        (self.target, self.start, self.phase) = (target, now, phase);
    }
}
