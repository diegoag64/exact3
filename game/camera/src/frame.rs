//! [`Frame`]: fits every entity carrying a named component inside the safe rectangle
//! with a margin, under orthographic or perspective projection.

use crate::math::{
    basis, check_finite, check_ge0, check_lens, check_pos, check_quat, clamp_f32, hold_if_empty,
    middle, ndc_box, pose, project_ndc, smooth_f32, smooth_vec3, Sample,
};
use crate::{is_fault, rig_impl, seeded_fn, Hook, RigTick, Shot};
use core::cell::{Cell, RefCell};
use exact_game_core::{Camera, Lens, Read, Size, Stored, WorldPose};
use exact_game_math::{tan, Quat, Vec2, Vec3};

/// What a frame refuses whose camera a float cannot hold: its points are too far
/// out for the fit's sums.
const TOO_FAR: &str = "the camera framing these points (frame points nearer the origin)";

fn collect<C: Stored>(w: &Read, out: &mut Vec<Vec3>) -> u64 {
    out.clear();
    w.query::<(&WorldPose, &C)>()
        .for_each_entity(|e, (p, _)| out.push(w.admit_world_pose(e, p).translation));
    out.len() as u64
}

fn count_outside(pts: &[Vec3], cam: &Camera, sz: Size, [x0, x1, y0, y1]: [f32; 4]) -> usize {
    let bad = |q: exact_game_math::Vec2| {
        q.x < x0 - 1e-4 || q.x > x1 + 1e-4 || q.y < y0 - 1e-4 || q.y > y1 + 1e-4
    };
    pts.iter()
        .filter(|&&p| project_ndc(cam, sz, p).is_none_or(bad))
        .count()
}

#[derive(Clone, Default)]
struct Motion {
    focus: Option<Vec3>,
    height: Option<f32>,
    goal: Option<Goal>,
    last: Option<Camera>,
    outside: usize,
    pending_cut: bool,
    was_empty: bool,
}

#[derive(Clone, Copy)]
struct Goal {
    focus: Vec3,
    height: Option<f32>,
}

#[derive(Clone, Copy)]
struct Projection {
    goal: Goal,
    focus: Vec3,
    height: Option<f32>,
    camera: Camera,
}

#[derive(Clone, Default)]
struct Points {
    sample: Option<Sample>,
    positions: Vec<Vec3>,
}

impl Points {
    fn sampled(&self, w: &Read) -> bool {
        self.sample.as_ref().is_some_and(|s| s.is(w, w.tick()))
    }
}

/// Frames every entity having a chosen component inside the safe rectangle with a margin.
///
/// # Work
/// Collects `(WorldPose, C)` once per world, tick and world revision, reading each
/// target once. Reframing and stepping share the collection when the world, tick and
/// revision agree, even when it is empty; a rig given another world collects again.
///
/// # Rest
/// With stationary targets under half-life `H`:
/// - Perspective: from camera distance `D` to its goal `want`, `Shot::moving` turns `false`
///   and the shot stops changing bit for bit at tick `ceil(H * log2(D / eps))` where
///   `eps = max(1e-4, |want| * 1e-4)` (`0` if `D == 0`, `1` if `H == 0` or `D <= eps`).
/// - Orthographic: at tick `max(N_focus, N_height)` using the same formula on focus
///   distance `D_f` (`eps_f = max(1e-4, |want_f| * 1e-4)`) and height delta `D_h`
///   (`eps_h = max(1e-4, |want_h| * 1e-4)`).
///
/// Where a tick's step is below a float's resolution at the camera's coordinates
/// (a long half-life far from the origin), the camera moves at that resolution, one
/// representable step a tick toward its goal, and so settles later than this; it never
/// jumps to its goal from outside `eps`.
#[derive(Clone)]
pub struct Frame {
    lens: Lens,
    collect: fn(&Read, &mut Vec<Vec3>) -> u64,
    rot: Quat,
    margin: f32,
    limits: (f32, f32),
    half_life: f32,
    points: RefCell<Points>,
    projected: Cell<Option<Projection>>,
    m: Motion,
    h: Hook<Motion>,
    #[cfg(debug_assertions)]
    reads: Cell<u64>,
}

impl Frame {
    /// Creates a framing rig targeting every entity with component `C` and [`WorldPose`].
    pub fn new<C: Stored>(lens: Lens) -> Self {
        check_lens(lens);
        let min = match lens {
            Lens::Perspective { near, .. } => near.max(1.0),
            _ => 1.0,
        };
        let max = (min * 1000.0).min(f32::MAX);
        Self {
            lens,
            collect: collect::<C>,
            rot: Quat::IDENTITY,
            margin: 0.05,
            limits: (min, max),
            half_life: 0.0,
            points: RefCell::default(),
            projected: Cell::new(None),
            m: Motion::default(),
            h: Hook::default(),
            #[cfg(debug_assertions)]
            reads: Cell::new(0),
        }
    }

    /// Sets the camera's fixed orientation.
    pub fn rotation(mut self, rotation: Quat) -> Self {
        self.rot = check_quat(rotation, "frame rotation");
        self
    }

    /// Sets the margin kept clear on each edge as a fraction of the safe rect (`0.0..0.5`).
    pub fn margin(mut self, fraction: f32) -> Self {
        if !(0.0..0.5).contains(&fraction) {
            crate::refusal::frame_margin();
        }
        self.margin = fraction;
        self
    }

    /// Sets greatest zoom (`min`: smallest ortho height or perspective distance) and
    /// least zoom (`max`). Refuses non-positive or inverted limits.
    pub fn limits(mut self, min: f32, max: f32) -> Self {
        check_pos(min, "frame min");
        check_pos(max, "frame max");
        if min > max {
            crate::refusal::frame_limits();
        }
        self.limits = (min, max);
        self
    }

    /// Sets smoothing half-life in ticks (`>= 0`).
    pub fn half_life(mut self, ticks: f32) -> Self {
        check_ge0(&[ticks], "frame half_life");
        self.half_life = ticks;
        self
    }

    /// Number of targets that fell outside the safe rectangle with margin (or behind
    /// the perspective near plane) on the last step.
    pub fn outside_count(&self) -> usize {
        self.m.outside
    }

    /// Targets read from the world since creation or last [`Frame::reset_work`].
    #[cfg(debug_assertions)]
    pub fn targets_read(&self) -> u64 {
        self.reads.get()
    }

    /// Resets the development target-read counter.
    #[cfg(debug_assertions)]
    pub fn reset_work(&mut self) {
        self.reads.set(0);
    }

    seeded_fn!();

    fn fallback(&self) -> Camera {
        let lens = match self.lens {
            Lens::Orthographic { .. } => Lens::orthographic(self.limits.0),
            l => l,
        };
        Camera::new(pose(Vec3::ZERO, self.rot), lens)
    }

    fn fit_ortho(
        &self,
        points: &[Vec3],
        ndc: [f32; 4],
        sz: Size,
        axes: (Vec3, Vec3, Vec3),
    ) -> (Goal, bool) {
        let ([x0, x1, y0, y1], (r, u, b), asp) = (ndc, axes, sz.width / sz.height);
        let mut ext = [[f32::INFINITY, f32::NEG_INFINITY]; 3];
        for &p in points {
            for (e, v) in ext.iter_mut().zip([r.dot(p), u.dot(p), b.dot(p)]) {
                *e = [e[0].min(v), e[1].max(v)];
            }
        }
        let (hx, hy) = (0.5 * (x1 - x0), 0.5 * (y1 - y0));
        let need_h =
            ((ext[0][1] - ext[0][0]) / (hx * asp)).max((ext[1][1] - ext[1][0]) / hy) * (1.0 + 1e-4);
        let want_h = clamp_f32(need_h, self.limits.0, self.limits.1);
        let mid = |i: usize| middle(ext[i][0], ext[i][1]);
        let want_f = r * mid(0) + u * mid(1) + b * mid(2);
        check_finite(&[want_f.x, want_f.y, want_f.z], TOO_FAR);
        (
            Goal {
                focus: want_f,
                height: Some(want_h),
            },
            want_h >= need_h,
        )
    }

    fn fit_persp(
        &self,
        projection: (f32, f32),
        points: &[Vec3],
        ndc: [f32; 4],
        sz: Size,
        axes: (Vec3, Vec3, Vec3),
        shift: Vec2,
    ) -> (Goal, bool) {
        let (fy, near) = projection;
        let ([x0, x1, y0, y1], (r, u, b)) = (ndc, axes);
        let ky = tan(fy * 0.5);
        let kx = ky * (sz.width / sz.height);
        let (ax0, ax1, ay0, ay1) = (
            (x0 - shift.x) * kx,
            (x1 - shift.x) * kx,
            (y0 - shift.y) * ky,
            (y1 - shift.y) * ky,
        );
        let (inf, ninf) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut m = [ninf, inf, ninf, inf];
        let (mut b0, mut b1) = (inf, ninf);
        for &p in points {
            let (pr, pu, pb) = (r.dot(p), u.dot(p), b.dot(p));
            m[0] = m[0].max(pr + ax1 * pb);
            m[1] = m[1].min(pr + ax0 * pb);
            m[2] = m[2].max(pu + ay1 * pb);
            m[3] = m[3].min(pu + ay0 * pb);
            (b0, b1) = (b0.min(pb), b1.max(pb));
        }
        let cb_min = ((m[0] - m[1]) / (ax1 - ax0))
            .max((m[2] - m[3]) / (ay1 - ay0))
            .max(b1 + near);
        let b_mid = middle(b0, b1);
        let pad = (cb_min - b0).max(1.0) * 1e-4;
        let dist = clamp_f32(cb_min + pad - b_mid, self.limits.0, self.limits.1);
        let cb = if is_fault!(self, FrameBreaksLimit) {
            (b_mid + dist).max(b1 + near)
        } else {
            b_mid + dist
        };
        let cr = middle(m[0] - ax1 * cb, m[1] - ax0 * cb);
        let cu = middle(m[2] - ay1 * cb, m[3] - ay0 * cb);
        let want = r * cr + u * cu + b * cb;
        check_finite(&[want.x, want.y, want.z], TOO_FAR);
        (
            Goal {
                focus: want,
                height: None,
            },
            cb > cb_min,
        )
    }

    fn fit(&self, at: &RigTick, points: &[Vec3]) -> (Goal, Vec2, [f32; 4], bool) {
        let rect = if is_fault!(self, FrameWholeView) {
            crate::safe_rect(at.size, exact_game_core::Insets::default())
        } else {
            at.safe
        };
        let (ndc, axes) = (ndc_box(at.size, rect, self.margin), basis(self.rot));
        let [x0, x1, y0, y1] = ndc;
        let shift = Vec2::new(0.5 * (x0 + x1), 0.5 * (y0 + y1));
        let (goal, fits) = match self.lens {
            Lens::Orthographic { .. } => self.fit_ortho(points, ndc, at.size, axes),
            Lens::Perspective { fov_y, near, .. } => {
                self.fit_persp((fov_y, near), points, ndc, at.size, axes, shift)
            }
            other => crate::refusal::frame_lens(other),
        };
        (goal, shift, ndc, fits)
    }

    fn camera(&self, focus: Vec3, height: Option<f32>, shift: Vec2) -> Camera {
        let lens = height
            .map_or(self.lens, Lens::orthographic)
            .with_shift(shift);
        Camera::new(pose(focus, self.rot), lens)
    }

    fn sample_points(&self, w: &Read, points: &mut Points) {
        let _reads = (self.collect)(w, &mut points.positions);
        points.sample = Some(Sample::of(w, w.tick()));
        #[cfg(debug_assertions)]
        self.reads.set(self.reads.get() + _reads);
    }

    fn step_inner(&mut self, w: &Read, at: &RigTick) -> Shot {
        let fb = self.fallback();
        if let Some(projected) = self.projected.take() {
            self.m.focus = Some(projected.focus);
            self.m.height = projected.height;
            self.m.goal = Some(projected.goal);
            self.m.last = Some(projected.camera);
        }
        if let Some(held) = hold_if_empty(at, &mut self.m.last, &mut self.m.was_empty, || fb) {
            return held;
        }
        if std::mem::take(&mut self.m.was_empty) {
            (self.m, self.m.pending_cut) = (Motion::default(), true);
        }
        let cut = std::mem::take(&mut self.m.pending_cut);
        #[cfg(debug_assertions)]
        if is_fault!(self, FrameSkipsUnchanged) {
            if let Some(cam) = self.m.last {
                return self.h.shot(cam, cut, false);
            }
        }
        let mut points = self.points.borrow_mut();
        if !points.sampled(w) {
            self.sample_points(w, &mut points);
        }
        #[cfg(debug_assertions)]
        if is_fault!(self, FrameWalksTwice) {
            self.sample_points(w, &mut points);
        }
        if points.positions.is_empty() {
            self.m.outside = 0;
            return Shot::new(self.m.last.unwrap_or(fb), cut, false);
        }
        let (goal, shift, ndc, fits) = self.fit(at, &points.positions);
        let hl = self.half_life;
        let focus = self
            .m
            .focus
            .map_or(goal.focus, |p| smooth_vec3(p, goal.focus, hl, 1e-4));
        let height = goal.height.map(|want| {
            self.m
                .height
                .map_or(want, |p| smooth_f32(p, want, hl, 1e-4))
        });
        let cam = self.camera(focus, height, shift);
        let moving = focus != goal.focus || height != goal.height;
        self.m.outside = if !moving && fits {
            0
        } else {
            count_outside(&points.positions, &cam, at.size, ndc)
        };
        (self.m.focus, self.m.height, self.m.goal) = (Some(focus), height, Some(goal));
        self.m.last = Some(cam);
        self.h.shot(cam, cut, moving)
    }

    fn reframe_inner(&self, w: &Read, at: &RigTick) -> Option<Camera> {
        self.reframe_projection(w, at).map(|p| p.camera)
    }

    /// The projected shot moves while the stepped lag does. With no target left
    /// the shown camera rests, so a paused view asks for no further frame.
    fn reframe_shot_inner(&self, w: &Read, at: &RigTick, previous: Shot) -> Shot {
        match self.reframe_projection(w, at) {
            Some(p) => {
                let moving = p.focus != p.goal.focus || p.height != p.goal.height;
                self.h.shot(p.camera, previous.cut, moving)
            }
            None => Shot::new(previous.camera, previous.cut, false),
        }
    }

    fn reframe_projection(&self, w: &Read, at: &RigTick) -> Option<Projection> {
        let mut points = self.points.borrow_mut();
        let sample = (!points.sampled(w)).then(|| {
            let mut sample = Points::default();
            self.sample_points(w, &mut sample);
            sample
        });
        let projection = self.project(at, &sample.as_ref().unwrap_or(&points).positions);
        if let Some(sample) = sample {
            *points = sample;
        }
        if let Some(p) = projection {
            self.projected.set(Some(p));
        }
        projection
    }

    fn project(&self, at: &RigTick, positions: &[Vec3]) -> Option<Projection> {
        if positions.is_empty() {
            return None;
        }
        let (goal, shift, _, _) = self.fit(at, positions);
        // Every resize of this tick projects the same lag from its stepped fit.
        let focus = self
            .m
            .focus
            .zip(self.m.goal)
            .map_or(goal.focus, |(now, previous)| {
                goal.focus + (now - previous.focus)
            });
        let height = goal.height.map(|height| {
            let lag = self
                .m
                .height
                .zip(self.m.goal.and_then(|previous| previous.height))
                .map_or(0.0, |(now, want)| now - want);
            clamp_f32(height + lag, self.limits.0, self.limits.1)
        });
        let camera = self.camera(focus, height, shift);
        Some(Projection {
            goal,
            focus,
            height,
            camera,
        })
    }

    fn cut_inner(&mut self) {
        self.projected.set(None);
        self.points.get_mut().sample = None;
        if is_fault!(self, CutSkipsReset) {
            (self.m.focus, self.m.height) = (None, None);
        } else {
            self.m = Motion::default();
        }
        self.m.pending_cut = true;
    }
}

rig_impl!(Frame, reframe_shot_inner);

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::collect;
    use exact_game_core::{
        math::Pose, Game, HierFault, Identity, Input, Registration, Sim, Transform, World,
    };

    struct Point;
    impl Game for Point {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(w: &mut World, _: &()) {
            let mut pose = Pose::IDENTITY;
            pose.translation.x = -0.0;
            w.spawn(Transform(pose));
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }

    #[test]
    fn seeded_raw_frame_collection_retains_a_different_point() {
        let sim = Sim::new::<Point>((), 1, Identity::default()).unwrap();
        let mut points = Vec::new();
        assert_eq!(collect::<Transform>(&sim.world(), &mut points), 1);
        assert_eq!(points[0].x.to_bits(), 0);
        sim.inject_hier(HierFault::CopyAsGiven);
        assert_eq!(collect::<Transform>(&sim.world(), &mut points), 1);
        assert_eq!(points[0].x.to_bits(), (-0.0f32).to_bits());
    }
}
