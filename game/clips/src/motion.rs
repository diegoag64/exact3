//! Values anchored at a tick and evaluated in closed form: the core's `Track`
//! retargeted, and a spring.

use crate::clip::ClipError;
use crate::{seeded, Seeded, UNSEEDED};
use core::f64::consts::TAU;
use exact_game_core::math::{exp, sin_cos, Lerp, Quat, Vec2, Vec3};
use exact_game_core::{Curve, Data, Tick, Track};

/// A value whose `Lerp` is affine, `a + (b − a)·t`, so a mix can be inverted: numbers,
/// vectors, colours and arrays of them. A rotation is not: its `Lerp` brings the mix
/// back to length one.
pub trait Affine: Lerp {}

impl Affine for f32 {}
impl Affine for Vec2 {}
impl Affine for Vec3 {}
impl<T: Affine, const N: usize> Affine for [T; N] {}

/// A track retargeted from where it is.
pub trait Retarget<T>: Sized {
    /// A track that starts at `now` from the value this one has at `now` and `phase`,
    /// keeps its curve, and reaches `target` `ticks` later; its value at `now` and
    /// `phase` is this one's.
    ///
    /// A track starts at a whole tick, so at a phase past zero the new track's start
    /// value is the one whose curve passes through the value there: exact for an
    /// [`Affine`] value, and refused for a rotation until the core's `Track` can start
    /// between ticks. Refused over zero ticks, which would jump to the target, and where
    /// the new curve is within 2^-10 of its end at `phase`: the start would be more than
    /// 2^10 times as far from the target as the value, and its rounding would move it.
    fn retarget(&self, now: Tick, phase: f32, target: T, ticks: u32) -> Result<Self, ClipError>;
}

impl<T: Affine> Retarget<T> for Track<T> {
    fn retarget(&self, now: Tick, phase: f32, target: T, ticks: u32) -> Result<Self, ClipError> {
        from_here(self, now, phase, target, ticks, UNSEEDED)
    }
}

impl Retarget<Quat> for Track<Quat> {
    fn retarget(&self, now: Tick, phase: f32, target: Quat, ticks: u32) -> Result<Self, ClipError> {
        if phase != 0.0 {
            return Err(ClipError(format!(
                "a rotation's track retargeted at phase {phase}: a track starts at a whole \
                 tick, and a rotation's mix cannot be inverted to start between ticks; \
                 retarget at phase 0, or retarget with the core's `Track::retarget` once a \
                 track can start between ticks"
            )));
        }
        from_here(self, now, phase, target, ticks, UNSEEDED)
    }
}

/// [`Retarget::retarget`] of an affine value, with a seed.
#[cfg(debug_assertions)]
pub fn retarget_seeded<T: Affine>(
    track: &Track<T>,
    now: Tick,
    phase: f32,
    target: T,
    ticks: u32,
    seeded: Seeded,
) -> Result<Track<T>, ClipError> {
    from_here(track, now, phase, target, ticks, seeded)
}

/// The least distance from its end a retarget's curve may be at its phase.
const NEAR: f32 = 1.0 / 1024.0;

fn from_here<T: Lerp>(
    track: &Track<T>,
    now: Tick,
    phase: f32,
    target: T,
    ticks: u32,
    seeded: Seeded,
) -> Result<Track<T>, ClipError> {
    if ticks == 0 || !(0.0..1.0).contains(&phase) {
        return Err(ClipError(format!(
            "a track retargeted over {ticks} ticks at phase {phase}: give it at least one \
             tick, at a phase from 0 to below 1, or it jumps to its target"
        )));
    }
    let here = match seeded!(seeded, TweenFromStart) {
        true => track.value,
        false => track.at(now, phase),
    };
    // How far the new track's curve is at `phase`: the same curve from zero to one.
    let curve = track.curve;
    let probe = Track {
        value: 0.0f32,
        target: 1.0,
        start: now,
        ticks,
        curve,
    };
    let eased = probe.at(now, phase);
    if 1.0 - eased < NEAR && !seeded!(seeded, NearOneKept) {
        return Err(ClipError(format!(
            "a track retargeted over {ticks} ticks at phase {phase} is {eased} of the way \
             along its curve, within 2^-10 of its end, where the start it would take is so \
             far from the target that rounding moves the value; retarget at an earlier phase \
             or over more ticks"
        )));
    }
    let value = match eased > 0.0 && eased < 1.0 && curve != Curve::Step {
        true => target.lerp(here, 1.0 / (1.0 - eased)),
        false => here,
    };
    Ok(Track {
        value,
        target,
        start: now,
        ticks,
        curve,
    })
}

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

/// `x` less its integer part below it: in `0..1`, exactly, for `|x|` below 2^62.
fn fract(x: f64) -> f64 {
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
        let refuse = |what: &str| {
            Err(ClipError(format!(
                "a spring of stiffness {k}, damping {c} and mass {m} at {hz} ticks a \
                 second: {what}"
            )))
        };
        let state = [self.value, self.velocity, self.target, self.phase, k, c, m];
        if !state.iter().all(|x| x.is_finite()) {
            return refuse("give it finite numbers");
        }
        match () {
            _ if hz == 0 => return refuse("give it a tick rate above zero"),
            _ if k <= 0.0 => return refuse("raise its stiffness above zero"),
            _ if m <= 0.0 => return refuse("raise its mass above zero"),
            _ if c < 0.0 => return refuse("raise its damping to zero or more"),
            _ => {}
        }
        let w0 = (f64::from(k) / f64::from(m)).sqrt();
        let x0 = (f64::from(self.value) - f64::from(self.target)).abs();
        let v0 = f64::from(self.velocity).abs();
        let max = f64::from(f32::MAX);
        if f64::from(self.target).abs() + x0 + v0 / w0 > max {
            return refuse(
                "it can swing past what an `f32` holds; lower its velocity or its mass, or \
                 raise its stiffness",
            );
        }
        if v0 + x0 * w0 > max {
            return refuse(
                "it can move faster than an `f32` holds; lower its stiffness or its \
                 distance from the target, or raise its mass",
            );
        }
        let turns = (-self.rates().2).max(0.0).sqrt() / (TAU * f64::from(hz));
        if turns >= TURNS {
            return refuse(&format!(
                "it turns {turns:e} times a tick, 2^28 or more, and would lose its phase; \
                 lower its stiffness, or raise its mass, its damping or the tick rate"
            ));
        }
        Ok(())
    }

    /// The value and the velocity a second at a tick and a phase, at `hz` ticks a
    /// second; at the start before it. Evaluated in `f64`: the discriminant is taken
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
            panic!("{why}");
        }
        let whole = now.0.saturating_sub(self.start.0);
        let part = f64::from(phase) - f64::from(self.phase);
        let (whole, part) = match whole == 0 && part < 0.0 {
            true => (0, 0.0),
            false => (whole, part),
        };
        let t = (whole as f64 + part) / f64::from(hz);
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
