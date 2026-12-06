//! [`Blend`]: smoothly transitions between rigs over ticks with a [`Curve`],
//! stepping both through the blend, dropping the first when done, and cutting at once.

use crate::math::{blend_camera, hold_if_empty};
use crate::{is_fault, rig_impl, seeded_fn, Framed, Hook, Rig, RigTick, Shot};
use core::cell::Cell;
use exact_game_core::{Camera, Curve, Read};

#[derive(Clone)]
struct Motion {
    elapsed: u32,
    duration: u32,
    curve: Curve,
    /// The camera last shown, by a step or a projection.
    last: Cell<Option<Camera>>,
    pending_cut: bool,
    was_empty: bool,
}

/// Switches between boxed rigs by blending over ticks or cutting immediately.
///
/// # Rest
/// For a blend of `duration` ticks into a destination rig that settles in `N_to` ticks,
/// `Shot::moving` stays `true` for every tick `1..duration` (including under `Curve::Step`)
/// and turns `false` at tick `max(duration, N_to)`.
#[derive(Clone)]
pub struct Blend {
    from: Option<Framed<Box<dyn Rig>>>,
    to: Framed<Box<dyn Rig>>,
    m: Motion,
    h: Hook<Motion>,
}

impl Blend {
    /// Wraps one active rig with no blend in progress.
    pub fn of(rig: impl Rig) -> Self {
        Self::raw(None, Box::new(rig), 0, Curve::Linear)
    }

    /// Blends from `from` to `to` over `duration` ticks with `curve` (`0` cuts to `to` as a fresh rig).
    pub fn between(from: impl Rig, to: impl Rig, duration: u32, curve: Curve) -> Self {
        if duration == 0 {
            drop(from);
            let mut b = Self::of(to);
            b.cut_inner();
            return b;
        }
        Self::raw(Some(Box::new(from)), Box::new(to), duration, curve)
    }

    fn raw(from: Option<Box<dyn Rig>>, to: Box<dyn Rig>, duration: u32, curve: Curve) -> Self {
        let m = Motion {
            elapsed: 0,
            duration,
            curve,
            last: Cell::new(None),
            pending_cut: false,
            was_empty: false,
        };
        Self {
            from: from.map(Framed::new),
            to: Framed::new(to),
            m,
            h: Hook::default(),
        }
    }

    fn clear_blend(&mut self, cut: bool) {
        (
            self.from,
            self.m.elapsed,
            self.m.duration,
            self.m.pending_cut,
        ) = (None, 0, 0, cut);
    }

    /// Starts blending from the current rig (including any active blend) to `next` (`0` cuts to `next`).
    pub fn blend_to(&mut self, next: impl Rig, duration: u32, curve: Curve) {
        if duration == 0 {
            return self.cut_to_inner(next, is_fault!(self, ZeroBlendSkipsReset));
        }
        self.h.pull(&mut self.m);
        let next = Framed::<Box<dyn Rig>>::new(Box::new(next));
        if is_fault!(self, BlendInterruptDropsRunning) {
            self.clear_blend(false);
            (self.to, self.m.curve) = (next, curve);
        } else {
            let old = std::mem::replace(&mut self.to, next);
            let prior: Framed<Box<dyn Rig>> = match self.from.take() {
                None => old,
                Some(f) => {
                    let blend = Blend {
                        from: Some(f),
                        to: old,
                        m: self.m.clone(),
                        h: self.h.unshared(),
                    };
                    Framed {
                        shot: blend
                            .m
                            .last
                            .get()
                            .map(|camera| Shot::new(camera, false, true))
                            .into(),
                        rig: Box::new(blend),
                    }
                }
            };
            (self.from, self.m.elapsed, self.m.duration, self.m.curve) =
                (Some(prior), 0, duration, curve);
        }
        self.h.push(&self.m);
    }

    /// Replaces the active rig at once, dropping any prior rig, calling [`Rig::cut`] on `next`,
    /// and setting `Shot::cut` on the next step.
    pub fn cut_to(&mut self, next: impl Rig) {
        self.cut_to_inner(next, is_fault!(self, CutSkipsReset));
    }

    fn cut_to_inner(&mut self, next: impl Rig, skip_reset: bool) {
        self.h.pull(&mut self.m);
        self.clear_blend(true);
        self.m.last.set(None);
        self.to = Framed::new(Box::new(next));
        if !skip_reset {
            self.to.cut();
        }
        self.h.push(&self.m);
    }

    /// Returns true while a blend from a previous rig is active.
    pub fn is_blending(&self) -> bool {
        self.from.is_some()
    }

    seeded_fn!();

    /// Sets a running blend's count of elapsed ticks, so a check reaches the end of
    /// a long blend without stepping through it.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn elapse_to(&mut self, elapsed: u32) {
        self.h.pull(&mut self.m);
        self.m.elapsed = elapsed;
        self.h.push(&self.m);
    }

    fn step_inner(&mut self, w: &Read, at: &RigTick) -> Shot {
        let fb = || self.to.step(w, at).camera;
        if let Some(held) = hold_if_empty(at, self.m.last.get_mut(), &mut self.m.was_empty, fb) {
            return held;
        }
        if std::mem::take(&mut self.m.was_empty) {
            self.clear_blend(true);
            self.m.last.set(None);
            self.to.cut();
        }
        let to_s = self.to.step(w, at);
        let own_cut = std::mem::take(&mut self.m.pending_cut);
        let (cam, cut, moving) = if let Some(from_rig) = self.from.as_mut() {
            let from_s = if is_fault!(self, BlendSkipsFrom) {
                to_s
            } else {
                from_rig.step(w, at)
            };
            self.m.elapsed = self.m.elapsed.saturating_add(1);
            if self.m.elapsed >= self.m.duration {
                self.from = None;
                (to_s.camera, to_s.cut || own_cut, to_s.moving)
            } else {
                let (counts, short) = (
                    (self.m.elapsed, self.m.duration),
                    !is_fault!(self, BlendLongArc),
                );
                let cam = blend_camera(from_s.camera, to_s.camera, self.m.curve, counts, short);
                (cam, from_s.cut || to_s.cut || own_cut, true)
            }
        } else {
            (to_s.camera, to_s.cut || own_cut, to_s.moving)
        };
        self.m.last.set(Some(cam));
        self.h.shot(cam, cut, moving)
    }

    fn cut_inner(&mut self) {
        self.clear_blend(true);
        self.m.last.set(None);
        self.to.cut();
    }

    fn reframe_inner(&self, w: &Read, at: &RigTick) -> Option<Camera> {
        let camera = self.mixed(w, at)?;
        self.m.last.set(Some(camera));
        Some(camera)
    }

    fn reframe_shot_inner(&self, w: &Read, at: &RigTick, previous: Shot) -> Shot {
        let waiting = self.m.pending_cut && self.m.last.get().is_none();
        let shot = if self.from.is_none() && !waiting {
            let Some(shot) = self.to.project(w, at) else {
                return previous;
            };
            self.h.shot(shot.camera, previous.cut, shot.moving)
        } else {
            let Some(camera) = self.mixed(w, at) else {
                return previous;
            };
            // A blend in progress moves until it ends; one held by an empty view
            // starts over at its next step.
            let blending = self.from.is_some() && !self.m.was_empty;
            self.h
                .shot(camera, previous.cut, blending || previous.moving)
        };
        self.m.last.set(Some(shot.camera));
        shot
    }

    fn mixed(&self, w: &Read, at: &RigTick) -> Option<Camera> {
        if self.m.pending_cut && self.m.last.get().is_none() {
            return None;
        }
        let Some(from) = &self.from else {
            return self.to.reframe(w, at);
        };
        if self.m.elapsed == 0 {
            return from.reframe(w, at).or_else(|| self.to.reframe(w, at));
        }
        let b = self.to.reframe(w, at)?;
        Some(blend_camera(
            from.reframe(w, at)?,
            b,
            self.m.curve,
            (self.m.elapsed, self.m.duration),
            !is_fault!(self, BlendLongArc),
        ))
    }
}

rig_impl!(Blend, reframe_shot_inner);
