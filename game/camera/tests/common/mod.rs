//! Shared helpers for the camera rig acceptance checks.
#![allow(dead_code)]

pub mod script;

use self::Shared as Cell;
use exact_game_camera::{safe_rect, Rig, RigTick, Shot};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::{
    Camera, Entity, Identity, Insets, Lens, Read, Rect, Settings, Sim, Size, Tick, Transform,
};
use exact_game_render_core::ViewMath;
use script::{hero_of, Stage, StageArgs};
use std::sync::Arc as Rc;

pub type Check = Result<(), String>;

#[cfg(debug_assertions)]
pub type Seed = Option<exact_game_camera::CameraFault>;
#[cfg(not(debug_assertions))]
pub type Seed = Option<()>;

#[macro_export]
macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        let holds: bool = $cond;
        if !holds {
            return Err(format!($($why)+));
        }
    };
}

/// Requires a check to refuse a seeded failure for the stated reason.
#[track_caller]
pub fn refused(check: Check, why: &str) {
    let found = check.expect_err("the check passed a seeded failure");
    println!("refused: {found}");
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

pub fn new_stage() -> (Sim, Entity) {
    let sim = Sim::new::<Stage>(StageArgs { scripted: false }, 1, Identity::default())
        .expect("stage registration");
    let hero = hero_of(&sim.world());
    (sim, hero)
}

pub fn move_hero(sim: &mut Sim, hero: Entity, pos: Vec3) {
    sim.edit(|w| {
        w.require_mut::<Transform>(hero).0.translation = pos;
    });
}

pub fn same_vec3_bits(a: Vec3, b: Vec3) -> bool {
    a.x.to_bits() == b.x.to_bits()
        && a.y.to_bits() == b.y.to_bits()
        && a.z.to_bits() == b.z.to_bits()
}

pub fn same_quat_bits(a: Quat, b: Quat) -> bool {
    a.x.to_bits() == b.x.to_bits()
        && a.y.to_bits() == b.y.to_bits()
        && a.z.to_bits() == b.z.to_bits()
        && a.w.to_bits() == b.w.to_bits()
}

pub fn same_pose_bits(a: Pose, b: Pose) -> bool {
    same_vec3_bits(a.translation, b.translation)
        && same_quat_bits(a.rotation, b.rotation)
        && same_vec3_bits(a.scale, b.scale)
}

pub fn same_camera_bits(a: Camera, b: Camera) -> bool {
    if !same_pose_bits(a.pose, b.pose)
        || a.lens.shift().x.to_bits() != b.lens.shift().x.to_bits()
        || a.lens.shift().y.to_bits() != b.lens.shift().y.to_bits()
    {
        return false;
    }
    match (a.lens, b.lens) {
        (Lens::Orthographic { height: ha, .. }, Lens::Orthographic { height: hb, .. }) => {
            ha.to_bits() == hb.to_bits()
        }
        (
            Lens::Perspective {
                fov_y: fa,
                near: na,
                ..
            },
            Lens::Perspective {
                fov_y: fb,
                near: nb,
                ..
            },
        ) => fa.to_bits() == fb.to_bits() && na.to_bits() == nb.to_bits(),
        _ => false,
    }
}

pub fn same_shot_bits(a: Shot, b: Shot) -> bool {
    same_camera_bits(a.camera, b.camera) && a.cut == b.cut && a.moving == b.moving
}

pub fn full_tick(tick: u64, size: Size) -> RigTick {
    RigTick::new(
        Tick(tick),
        size,
        Rect {
            x: 0.0,
            y: 0.0,
            width: size.width,
            height: size.height,
        },
        Settings::default(),
    )
}

pub fn inset_tick(tick: u64, size: Size, insets: Insets) -> RigTick {
    RigTick::new(
        Tick(tick),
        size,
        safe_rect(size, insets),
        Settings::default(),
    )
}

/// Projects a world point using the engine's own `ViewMath` at scale 1 (points == pixels).
pub fn project_point(cam: &Camera, size: Size, world: Vec3) -> Option<[f32; 3]> {
    let pixels = [size.width as u32, size.height as u32];
    ViewMath::of(cam, pixels).project(world)
}

/// Test probe rig recording step counts, cuts and drop notifications.
pub struct ProbeRig {
    pub camera: Camera,
    pub steps: Rc<Cell<u32>>,
    pub dropped: Rc<Cell<bool>>,
    pub moving: bool,
    pub pending_cut: bool,
}

impl ProbeRig {
    pub fn new(camera: Camera, steps: Rc<Cell<u32>>, dropped: Rc<Cell<bool>>) -> Self {
        Self {
            camera,
            steps,
            dropped,
            moving: false,
            pending_cut: false,
        }
    }
}

impl Clone for ProbeRig {
    fn clone(&self) -> Self {
        Self {
            camera: self.camera,
            steps: Rc::new(Cell::new(self.steps.get())),
            dropped: Rc::new(Cell::new(false)),
            moving: self.moving,
            pending_cut: self.pending_cut,
        }
    }
}

impl Rig for ProbeRig {
    fn step(&mut self, _w: &Read, _at: &RigTick) -> Shot {
        self.steps.set(self.steps.get() + 1);
        let cut = std::mem::take(&mut self.pending_cut);
        Shot::new(self.camera, cut, self.moving)
    }
    fn cut(&mut self) {
        self.pending_cut = true;
    }
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}

impl Drop for ProbeRig {
    fn drop(&mut self) {
        self.dropped.set(true);
    }
}

/// Small deterministic SplitMix64 generator for test fixtures.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform float in `[lo, hi]`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let u = ((self.next_u64() >> 40) as f32) / 16_777_215.0;
        lo + (hi - lo) * u
    }
}

/// Transfer-safe probe storage; each access releases its lock before a rig runs.
#[derive(Default)]
pub struct Shared<T>(std::sync::Mutex<T>);
impl<T> Shared<T> {
    pub fn new(value: T) -> Self {
        Self(std::sync::Mutex::new(value))
    }
    pub fn borrow(&self) -> std::sync::MutexGuard<'_, T> {
        self.0.lock().unwrap()
    }
    pub fn borrow_mut(&self) -> std::sync::MutexGuard<'_, T> {
        self.borrow()
    }
    pub fn set(&self, value: T) {
        *self.borrow_mut() = value;
    }
}
impl<T: Copy> Shared<T> {
    pub fn get(&self) -> T {
        *self.borrow()
    }
}
impl<T: Clone> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self::new(self.borrow().clone())
    }
}
