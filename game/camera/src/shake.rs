//! [`Shake`]: wraps any rig and adds a smooth, bounded, stateless offset from a
//! saved trauma component, zeroed when `settings.reduced_motion` is set.

use crate::is_fault;
use crate::math::{check_ge0, check_pos, clamp_f32, hold_if_empty};
use crate::{Hook, Rig, RigTick, Shot};
use exact_game_core::{Camera, Entity, Read, Saved, Stored};
use exact_game_math::{round, Lerp, Pose, Quat, Vec3};

trait TraumaRead: Send + 'static {
    fn read(&self, w: &Read) -> f32;
    fn clone_box(&self) -> Box<dyn TraumaRead>;
}

impl Clone for Box<dyn TraumaRead> {
    fn clone(&self) -> Self {
        (**self).clone_box()
    }
}

struct ComponentTrauma<C: Saved + Stored>(Option<Entity>, fn(&C) -> f32);

impl<C: Saved + Stored> TraumaRead for ComponentTrauma<C> {
    fn read(&self, w: &Read) -> f32 {
        match self.0 {
            Some(e) => w.get::<C>(e).map_or(0.0, |c| (self.1)(&c)),
            None => {
                let mut m = 0.0f32;
                w.query::<&C>().for_each(|c| {
                    let v = (self.1)(c);
                    if v.is_finite() {
                        m = m.max(v);
                    }
                });
                m
            }
        }
    }
    fn clone_box(&self) -> Box<dyn TraumaRead> {
        Box::new(ComponentTrauma::<C>(self.0, self.1))
    }
}

fn noise_1d(seed: u64, ch: u64, tick: u64, freq_q16: u64) -> f32 {
    let mix = |mut x: u64| {
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    };
    let knot = |c: u64| {
        let h = mix(seed ^ mix(ch.wrapping_mul(0x517c_c1b7_2722_0a95).wrapping_add(c)));
        (((h >> 40) as u32) as f32 / 8_388_607.5) - 1.0
    };
    let ph = tick.wrapping_mul(freq_q16);
    let (cell, u) = (ph >> 16, ((ph & 0xffff) as f32) * (1.0 / 65_536.0));
    knot(cell).lerp(
        knot(cell.wrapping_add(1)),
        u * u * u * (u * (u * 6.0 - 15.0) + 10.0),
    )
}

#[derive(Clone, Default)]
struct Params {
    seed: u64,
    max_t: Vec3,
    max_r: Vec3,
    freq_q16: u64,
    last: Option<Camera>,
    pending_cut: bool,
    was_empty: bool,
}

/// Wraps a rig and offsets its camera by a trauma value read from a saved component.
///
/// # Rest
/// `Shake` is stateless: while trauma is finite and `> 0` with `!settings.reduced_motion`,
/// `Shot::moving` is always `true`. Once trauma reaches `<= 0` (or `reduced_motion` is set),
/// it adds `0` ticks and propagates the wrapped rig's `moving` flag unchanged.
#[derive(Clone)]
pub struct Shake<R: Rig> {
    inner: R,
    read_trauma: Box<dyn TraumaRead>,
    p: Params,
    h: Hook<()>,
    #[cfg(debug_assertions)]
    steps: u64,
}

impl<R: Rig> Shake<R> {
    /// Wraps `inner`, reading trauma in `0.0..=1.0` from saved component `C` on `source`.
    pub fn new<C: Saved + Stored>(inner: R, src: Entity, read: fn(&C) -> f32, seed: u64) -> Self {
        Self::with_reader(inner, Box::new(ComponentTrauma::<C>(Some(src), read)), seed)
    }

    /// Wraps `inner`, taking the maximum trauma across every entity having saved component `C`.
    pub fn max<C: Saved + Stored>(inner: R, read: fn(&C) -> f32, seed: u64) -> Self {
        Self::with_reader(inner, Box::new(ComponentTrauma::<C>(None, read)), seed)
    }

    fn with_reader(inner: R, read_trauma: Box<dyn TraumaRead>, seed: u64) -> Self {
        let p = Params {
            seed,
            max_t: Vec3::new(0.25, 0.25, 0.0),
            max_r: Vec3::new(0.0, 0.0, 0.03),
            freq_q16: 16_384,
            ..Params::default()
        };
        Self {
            inner,
            read_trauma,
            p,
            h: Hook::default(),
            #[cfg(debug_assertions)]
            steps: 0,
        }
    }

    /// Sets the greatest local translation offset `(right, up, back)`.
    pub fn max_translation(mut self, l: Vec3) -> Self {
        check_ge0(&[l.x, l.y, l.z], "shake max_translation");
        self.p.max_t = l;
        self
    }

    /// Sets the greatest local rotation offset `(pitch, yaw, roll)` in radians.
    pub fn max_rotation(mut self, l: Vec3) -> Self {
        check_ge0(&[l.x, l.y, l.z], "shake max_rotation");
        self.p.max_r = l;
        self
    }

    /// Sets the noise frequency in cycles per tick (`0 < freq <= 65536`).
    pub fn frequency(mut self, freq: f32) -> Self {
        check_pos(freq, "shake frequency");
        if freq > 65_536.0 {
            crate::refusal::shake_freq();
        }
        self.p.freq_q16 = (round(freq * 65_536.0) as u64).max(1);
        self
    }

    /// Borrows the wrapped rig.
    pub fn inner(&self) -> &R {
        &self.inner
    }

    /// Mutably borrows the wrapped rig.
    pub fn inner_mut(&mut self) -> &mut R {
        &mut self.inner
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seeded(mut self, fault: crate::CameraFault) -> Self {
        self.h.set(fault, &());
        self
    }
}

impl<R: Rig + Clone> Rig for Shake<R> {
    fn step(&mut self, w: &Read, at: &RigTick) -> Shot {
        #[cfg(debug_assertions)]
        if is_fault!(self, ShakeEmptyStepsInner) {
            let mut uncached = self.p.last;
            let fb = || self.inner.step(w, at).camera;
            if let Some(held) = hold_if_empty(at, &mut uncached, &mut self.p.was_empty, fb) {
                if self.p.last.is_some() {
                    let _ = self.inner.step(w, at);
                }
                return held;
            }
        }
        let fb = || self.inner.step(w, at).camera;
        if let Some(held) = hold_if_empty(at, &mut self.p.last, &mut self.p.was_empty, fb) {
            return held;
        }
        if std::mem::take(&mut self.p.was_empty) {
            (self.p.last, self.p.pending_cut) = (None, true);
            if !is_fault!(self, ShakeEmptySkipsCut) {
                self.inner.cut();
            }
        }
        let base_s = self.inner.step(w, at);
        let base = base_s.camera;
        let own_cut = std::mem::take(&mut self.p.pending_cut);
        #[cfg(debug_assertions)]
        let tick = {
            self.steps = self.steps.wrapping_add(1);
            if is_fault!(self, StatefulShake) {
                self.steps
            } else {
                at.tick.0
            }
        };
        #[cfg(not(debug_assertions))]
        let tick = at.tick.0;

        let raw = self.read_trauma.read(w);
        let shaking = !at.settings.reduced_motion && raw.is_finite() && raw > 0.0;
        let cam = if !shaking {
            base
        } else {
            let t = clamp_f32(raw, 0.0, 1.0);
            let n = |ch: u64| noise_1d(self.p.seed, ch, tick, self.p.freq_q16) * (t * t);
            let (mt, mr) = (self.p.max_t, self.p.max_r);
            let lt = Vec3::new(n(0) * mt.x, n(1) * mt.y, n(2) * mt.z);
            let q = Quat::from_axis_angle(Vec3::Y, n(4) * mr.y)
                * Quat::from_axis_angle(Vec3::X, n(3) * mr.x)
                * Quat::from_axis_angle(Vec3::Z, n(5) * mr.z);
            let p = Pose {
                translation: base.pose.translation + base.pose.rotation.rotate(lt),
                rotation: (base.pose.rotation * q).unit(),
                scale: base.pose.scale,
            };
            Camera::new(p, base.lens)
        };
        self.p.last = Some(cam);
        self.h
            .shot(cam, base_s.cut || own_cut, base_s.moving || shaking)
    }

    fn cut(&mut self) {
        (self.p.last, self.p.pending_cut) = (None, true);
        self.inner.cut();
    }

    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}
