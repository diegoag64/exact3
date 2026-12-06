//! [`Director`]: switches between a list of rigs based on the world, stepping
//! every rig each tick and blending or cutting on transitions.

use crate::math::{blend_camera, hold_if_empty, safe_shift};
use crate::{is_fault, rig_impl, seeded_fn, Framed, Hook, Rig, RigTick, Shot};
use core::cell::Cell;
use exact_game_core::{Camera, Curve, Read};
use exact_game_math::Vec2;

#[derive(Clone, Copy)]
enum FromCam {
    Rig(usize),
    Fixed(Camera, Vec2),
}

fn reframe_fixed(mut camera: Camera, old_shift: Vec2, shift: Vec2) -> Camera {
    camera.lens = camera
        .lens
        .with_shift(camera.lens.shift() + (shift - old_shift));
    camera
}

#[derive(Clone, Copy)]
enum Mix {
    Rig(usize),
    Blend(FromCam, usize, u32, u32, Curve),
}

impl Mix {
    fn eval(&mut self, shots: &[Shot], shift: Vec2, short: bool) -> Shot {
        match *self {
            Mix::Rig(i) => shots[i],
            Mix::Blend(from, to, el, dur, curve) => {
                let el = el.saturating_add(1);
                if el >= dur {
                    *self = Mix::Rig(to);
                    return shots[to];
                }
                *self = Mix::Blend(from, to, el, dur, curve);
                let (a_cam, a_cut) = match from {
                    FromCam::Rig(i) => (shots[i].camera, shots[i].cut),
                    FromCam::Fixed(cam, old) => (reframe_fixed(cam, old, shift), false),
                };
                let b = shots[to];
                let cam = blend_camera(a_cam, b.camera, curve, (el, dur), short);
                Shot::new(cam, a_cut || b.cut, true)
            }
        }
    }
}

#[derive(Clone, Default)]
struct Motion {
    live: Option<usize>,
    mix: Option<Mix>,
    last: Option<Camera>,
    last_shift: Vec2,
    pending_cut: bool,
    was_empty: bool,
    #[cfg(debug_assertions)]
    sticky_cut: bool,
    #[cfg(debug_assertions)]
    blend_nodes: usize,
}

/// Switches between a list of rigs using a pure function of the world (`fn(&Read) -> usize`).
/// Every child rig keeps stepping on every tick so a newly live rig is already in place.
/// At most one blend is held in flight: switching during a blend starts a new blend from
/// the running blend's current camera (held fixed) to the newly chosen rig.
///
/// # Rest
/// With a constant choice after switching to rig `i` (which settles in `N_i` ticks):
/// - Cut transition (`duration == 0`): `Shot::moving` turns `false` at tick `N_i`, and
///   `Shot::cut` is `true` on the switch tick alone.
/// - Blend transition of `duration` ticks: `Shot::moving` stays `true` through the blend
///   and turns `false` at tick `max(duration, N_i)` (counting the switch tick as tick 1).
#[derive(Clone)]
pub struct Director {
    rigs: Vec<Framed<Box<dyn Rig>>>,
    choose: fn(&Read) -> usize,
    duration: u32,
    curve: Curve,
    projected_mix: Cell<Option<(Camera, Vec2)>>,
    m: Motion,
    h: Hook<Motion>,
}

impl Director {
    /// Creates a director over `rigs`, selecting the live rig index with `choose`.
    /// Refuses an empty list.
    pub fn new(rigs: Vec<Box<dyn Rig>>, choose: fn(&Read) -> usize) -> Self {
        if rigs.is_empty() {
            crate::refusal::director_empty();
        }
        Self {
            rigs: rigs.into_iter().map(Framed::new).collect(),
            choose,
            duration: 0,
            curve: Curve::Linear,
            projected_mix: Cell::new(None),
            m: Motion::default(),
            h: Hook::default(),
        }
    }

    /// Blends transitions over `duration` ticks with `curve` (`0` cuts immediately).
    pub fn blend(mut self, duration: u32, curve: Curve) -> Self {
        (self.duration, self.curve) = (duration, curve);
        self
    }

    /// Cuts immediately whenever `choose` selects a different rig.
    pub fn cut_on_switch(mut self) -> Self {
        self.duration = 0;
        self
    }

    /// Index of the currently live rig, if stepped since creation or last cut.
    pub fn live(&self) -> Option<usize> {
        self.m.live
    }

    /// Returns true while a transition blend is active.
    pub fn is_blending(&self) -> bool {
        matches!(self.m.mix, Some(Mix::Blend(..)))
    }

    /// Number of active blend nodes currently held (0 when steady, at most 1 when blending).
    #[cfg(debug_assertions)]
    pub fn blend_nodes(&self) -> usize {
        self.m.blend_nodes
    }

    /// Mutably borrows child rig `index`.
    pub fn rig_mut(&mut self, index: usize) -> Option<&mut Box<dyn Rig>> {
        self.rigs.get_mut(index).map(|child| &mut child.rig)
    }

    seeded_fn!();

    /// Sets a running blend's count of elapsed ticks, so a check reaches the end of
    /// a long blend without stepping through it.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn elapse_to(&mut self, elapsed: u32) {
        self.h.pull(&mut self.m);
        if let Some(Mix::Blend(from, to, _, duration, curve)) = self.m.mix {
            self.m.mix = Some(Mix::Blend(from, to, elapsed, duration, curve));
        }
        self.h.push(&self.m);
    }

    fn step_inner(&mut self, w: &Read, at: &RigTick) -> Shot {
        if let Some((camera, shift)) = self.projected_mix.take() {
            (self.m.last, self.m.last_shift) = (Some(camera), shift);
        }
        let fb = || self.rigs[0].step(w, at).camera;
        if let Some(held) = hold_if_empty(at, &mut self.m.last, &mut self.m.was_empty, fb) {
            return held;
        }
        if std::mem::take(&mut self.m.was_empty) {
            self.cut_inner();
        }
        let (choice, len) = (self.choice(w), self.rigs.len());
        let skip = is_fault!(self, DirectorSkipsInactive);
        let (live, last) = (self.m.live.unwrap_or(choice), self.m.last);
        let mut shots = Vec::with_capacity(len);
        for (i, rig) in self.rigs.iter_mut().enumerate() {
            shots.push(if !skip || i == live || i == choice {
                rig.step(w, at)
            } else {
                Shot::new(last.unwrap_or_else(|| rig.step(w, at).camera), false, false)
            });
        }
        let mut sw_cut = false;
        if self.m.live.is_none() {
            (self.m.live, self.m.mix) = (Some(choice), Some(Mix::Rig(choice)));
        } else if self.m.live != Some(choice) {
            let prev = self.m.live.unwrap();
            self.m.live = Some(choice);
            if self.duration == 0 {
                (self.m.mix, sw_cut) = (Some(Mix::Rig(choice)), true);
                #[cfg(debug_assertions)]
                {
                    self.m.blend_nodes = 0;
                    self.m.sticky_cut |= is_fault!(self, DirectorStickyCut);
                }
            } else {
                let in_blend = self.is_blending();
                let from = if in_blend && !is_fault!(self, DirectorSwitchJumps) {
                    FromCam::Fixed(
                        self.m.last.expect("running blend has camera"),
                        self.m.last_shift,
                    )
                } else {
                    FromCam::Rig(prev)
                };
                self.m.mix = Some(Mix::Blend(from, choice, 0, self.duration, self.curve));
                #[cfg(debug_assertions)]
                {
                    let nest = in_blend && is_fault!(self, DirectorNestsBlends);
                    self.m.blend_nodes = if nest { self.m.blend_nodes + 1 } else { 1 };
                }
            }
        }
        let short = !is_fault!(self, BlendLongArc);
        let shift = safe_shift(at.size, at.safe);
        let out = self.m.mix.as_mut().expect("mix").eval(&shots, shift, short);
        #[cfg(debug_assertions)]
        if !self.is_blending() {
            self.m.blend_nodes = 0;
        }
        let own_cut = std::mem::take(&mut self.m.pending_cut);
        #[cfg(debug_assertions)]
        let sticky = is_fault!(self, DirectorStickyCut) && self.m.sticky_cut;
        #[cfg(not(debug_assertions))]
        let sticky = false;
        (self.m.last, self.m.last_shift) = (Some(out.camera), shift);
        self.h.shot(
            out.camera,
            out.cut || own_cut || sw_cut || sticky,
            out.moving,
        )
    }

    fn cut_inner(&mut self) {
        self.projected_mix.set(None);
        (self.m, self.m.pending_cut) = (Motion::default(), true);
        self.rigs.iter_mut().for_each(|r| r.cut());
    }

    fn choice(&self, w: &Read) -> usize {
        let choice = (self.choose)(w);
        if choice >= self.rigs.len() {
            crate::refusal::director_choice(choice, self.rigs.len());
        }
        choice
    }

    fn reframe_inner(&self, w: &Read, at: &RigTick) -> Option<Camera> {
        let shift = safe_shift(at.size, at.safe);
        let camera = match self.m.mix {
            None => self.rigs[self.choice(w)].reframe(w, at)?,
            Some(Mix::Rig(i)) => self.rigs[i].reframe(w, at)?,
            Some(Mix::Blend(..)) => self.mixed(w, at, shift)?,
        };
        self.projected_mix.set(Some((camera, shift)));
        Some(camera)
    }

    fn reframe_shot_inner(&self, w: &Read, at: &RigTick, previous: Shot) -> Shot {
        let shift = safe_shift(at.size, at.safe);
        // Before its first step the director shows the rig it would choose.
        let single = match self.m.mix {
            None => Some(self.choice(w)),
            Some(Mix::Rig(i)) => Some(i),
            Some(Mix::Blend(..)) => None,
        };
        let shot = if let Some(i) = single {
            let Some(shot) = self.rigs[i].project(w, at) else {
                return previous;
            };
            self.h.shot(shot.camera, previous.cut, shot.moving)
        } else {
            let Some(camera) = self.mixed(w, at, shift) else {
                return previous;
            };
            // A transition in progress moves until it ends.
            self.h.shot(camera, previous.cut, true)
        };
        self.projected_mix.set(Some((shot.camera, shift)));
        shot
    }

    fn mixed(&self, w: &Read, at: &RigTick, shift: Vec2) -> Option<Camera> {
        let Some(Mix::Blend(from, to, elapsed, duration, curve)) = self.m.mix else {
            return None;
        };
        let a = match from {
            FromCam::Rig(i) => self.rigs[i].reframe(w, at)?,
            FromCam::Fixed(cam, old) => reframe_fixed(cam, old, shift),
        };
        Some(blend_camera(
            a,
            self.rigs[to].reframe(w, at)?,
            curve,
            (elapsed, duration),
            !is_fault!(self, BlendLongArc),
        ))
    }
}

rig_impl!(Director, reframe_shot_inner);
