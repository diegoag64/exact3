//! [`Director`]: switches between a list of rigs based on the world, stepping
//! every rig each tick and blending or cutting on transitions.

use crate::math::{blend_camera, hold_if_empty};
use crate::{is_fault, rig_impl, seeded_fn, Hook, Rig, RigTick, Shot};
use exact_game_core::{Camera, Curve, Read};

#[derive(Clone, Copy)]
enum FromCam {
    Rig(usize),
    Fixed(Camera),
}

#[derive(Clone, Copy)]
enum Mix {
    Rig(usize),
    Blend(FromCam, usize, u32, u32, Curve),
}

impl Mix {
    fn eval(&mut self, shots: &[Shot], short: bool) -> Shot {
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
                    FromCam::Fixed(cam) => (cam, false),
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
    rigs: Vec<Box<dyn Rig>>,
    choose: fn(&Read) -> usize,
    duration: u32,
    curve: Curve,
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
            rigs,
            choose,
            duration: 0,
            curve: Curve::Linear,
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
        self.rigs.get_mut(index)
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
        let fb = || self.rigs[0].step(w, at).camera;
        if let Some(held) = hold_if_empty(at, &mut self.m.last, &mut self.m.was_empty, fb) {
            return held;
        }
        if std::mem::take(&mut self.m.was_empty) {
            self.cut_inner();
        }
        let (choice, len) = ((self.choose)(w), self.rigs.len());
        if choice >= len {
            crate::refusal::director_choice(choice, len);
        }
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
                    FromCam::Fixed(self.m.last.expect("running blend has camera"))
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
        let out = self.m.mix.as_mut().expect("mix").eval(&shots, short);
        #[cfg(debug_assertions)]
        if !self.is_blending() {
            self.m.blend_nodes = 0;
        }
        let own_cut = std::mem::take(&mut self.m.pending_cut);
        #[cfg(debug_assertions)]
        let sticky = is_fault!(self, DirectorStickyCut) && self.m.sticky_cut;
        #[cfg(not(debug_assertions))]
        let sticky = false;
        self.m.last = Some(out.camera);
        self.h.shot(
            out.camera,
            out.cut || own_cut || sw_cut || sticky,
            out.moving,
        )
    }

    fn cut_inner(&mut self) {
        (self.m, self.m.pending_cut) = (Motion::default(), true);
        self.rigs.iter_mut().for_each(|r| r.cut());
    }
}

rig_impl!(Director);
