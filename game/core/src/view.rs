//! Views (LLP 1183.000 F3): what only the host knows, read once a view at each
//! presented tick, and that view's own overlay of looks.
//!
//! The types here have no `Data` implementation, and nothing passed to `tick` or
//! `present` exposes one, so a size, a safe area, an anchor or a camera cannot
//! reach saved state.

use crate::looks::{Delta, Looks, Owner, RowKey};
use crate::math::Pose;
use crate::present::{Instance, Key, Run};
use crate::registry::Look;
use exact_game_store::Entity;

/// A size in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// A box in a view, in points from its top left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// What a view keeps clear at each edge, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// How a camera projects. A lens is made by a constructor and read by matching
/// with `..`, so it can gain a field (a shift, a far plane) or a kind without
/// breaking a game that makes or reads one.
///
/// ```compile_fail,E0639
/// use exact_game_core::*;
///
/// let lens = Lens::Perspective { fov_y: 1.0, near: 0.1 };
/// ```
///
/// ```
/// use exact_game_core::*;
///
/// let lens = Lens::perspective(1.0, 0.1);
/// assert!(matches!(lens, Lens::Perspective { near, .. } if near == 0.1));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Lens {
    /// Parallel rays: `height` world units fill the view's height.
    #[non_exhaustive]
    Orthographic { height: f32 },
    /// Rays from a point: `fov_y` is the vertical field of view in radians, and
    /// `near` the distance of the nearest thing drawn.
    #[non_exhaustive]
    Perspective { fov_y: f32, near: f32 },
}

impl Lens {
    /// Parallel rays: `height` world units fill the view's height.
    pub fn orthographic(height: f32) -> Lens {
        Lens::Orthographic { height }
    }

    /// Rays from a point, with a vertical field of view of `fov_y` radians, that
    /// draw nothing nearer than `near`.
    pub fn perspective(fov_y: f32, near: f32) -> Lens {
        Lens::Perspective { fov_y, near }
    }
}

/// A view's camera at one tick: where it is and how it projects. It belongs to the
/// view, like a size or an anchor: it has no encoding and is in no save and no hash.
///
/// It is made by [`Camera::new`], so it can gain a field without breaking a game:
///
/// ```compile_fail,E0639
/// use exact_game_core::*;
///
/// let (pose, lens) = (math::Pose::IDENTITY, Lens::orthographic(10.0));
/// let camera = Camera { pose, lens };
/// ```
///
/// ```
/// use exact_game_core::*;
///
/// let camera = Camera::new(math::Pose::IDENTITY, Lens::orthographic(10.0));
/// assert_eq!(camera.lens, Lens::orthographic(10.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Camera {
    pub pose: Pose,
    pub lens: Lens,
}

impl Camera {
    /// A camera at a pose, projecting through a lens.
    pub fn new(pose: Pose, lens: Lens) -> Camera {
        Camera { pose, lens }
    }
}

/// Which view of a world a `View` is. Its host gives it: the engine counts
/// nothing, so two hosts of one process number their views as they like. A
/// renderer keeps what it holds for a view under its id, so the views drawn by
/// one renderer have different ids.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(pub u32);

/// One view of a world: what the host knows about it, its overlay of looks and its
/// camera. A test builds one by hand.
#[derive(Default)]
pub struct View {
    id: ViewId,
    size: Size,
    scale: f32,
    safe_area: Insets,
    anchors: Vec<(String, Rect)>,
    looks: Looks,
    rows: Vec<RowKey>,
    /// Set while a run's declarations are applied. An application that a panic
    /// unwound out of leaves it set, and the one after it starts the overlay over.
    unfinished: bool,
    camera: Option<Camera>,
    /// The camera before the latest run of `view` changed it.
    camera_before: Option<Camera>,
}

impl View {
    /// The view `id`, of a size in points, at a number of pixels a point.
    pub fn new(id: ViewId, size: Size, scale: f32) -> View {
        View {
            id,
            size,
            scale,
            ..View::default()
        }
    }

    /// The id its host gave it.
    pub fn id(&self) -> ViewId {
        self.id
    }

    /// Changes the target's dimensions, keeping the overlay, camera and host facts.
    /// The host validates its size and scale before changing the surface.
    pub fn resize(&mut self, size: Size, scale: f32) {
        self.size = size;
        self.scale = scale;
    }

    /// Its size in pixels, each dimension rounded to the nearest: the size of the
    /// target a host draws it to.
    pub fn size_pixels(&self) -> [u32; 2] {
        let pixels = |points: f32| (points * self.scale + 0.5) as u32;
        [pixels(self.size.width), pixels(self.size.height)]
    }

    pub fn with_safe_area(mut self, safe_area: Insets) -> View {
        self.safe_area = safe_area;
        self
    }

    /// Names the box of something outside the world that the game points at.
    pub fn with_anchor(mut self, name: &str, rect: Rect) -> View {
        self.anchors.push((name.to_owned(), rect));
        self
    }

    /// The overlay the game's `view` declared for this view at its last run.
    pub fn looks(&self) -> &Looks {
        &self.looks
    }

    /// The camera the game's `view` set at its last run, and the camera before
    /// that run changed it: `None` when the run left it as it was, or set the
    /// first. A frame interpolates between the two, as it does a look's values.
    pub fn camera(&self) -> Option<(&Camera, Option<&Camera>)> {
        Some((self.camera.as_ref()?, self.camera_before.as_ref()))
    }

    pub(crate) fn tick(&self) -> ViewTick<'_> {
        ViewTick {
            view: self,
            run: Run::new((u32::MAX, u32::MAX)),
            camera: None,
        }
    }

    /// Makes the overlay and the camera what a run of `view` declared. An
    /// application that follows one a panic unwound out of (a look's comparison
    /// or its drop) first empties the overlay and forgets what was declared: a
    /// look that one installed is in no list of declared keys. `forget` keeps no
    /// camera before, and `keeps` the overlay of an unfinished application (two
    /// seeded faults).
    pub(crate) fn apply(
        &mut self,
        run: Run,
        camera: Option<Camera>,
        forget: bool,
        keeps: bool,
    ) -> ViewReport {
        if std::mem::replace(&mut self.unfinished, true) && !keeps {
            self.looks.clear();
            self.rows.clear();
        }
        let changed = camera.is_some() && camera != self.camera && !forget;
        self.camera_before = self.camera.filter(|_| changed);
        self.camera = camera;
        let mut delta = Delta::default();
        self.looks.begin(Vec::new());
        self.rows = self.looks.apply(&self.rows, run.rows, &mut delta, false);
        self.unfinished = false;
        let Delta {
            added,
            changed,
            removed,
            kept,
        } = delta;
        ViewReport {
            added,
            changed,
            removed,
            kept,
        }
    }
}

/// What one run of `view` did to a view's overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewReport {
    pub added: u64,
    pub changed: u64,
    pub removed: u64,
    pub kept: u64,
}

/// What `view` reads and writes: one view's facts, and its overlay. What it
/// declares replaces what the last run declared.
pub struct ViewTick<'a> {
    view: &'a View,
    run: Run,
    camera: Option<Camera>,
}

impl ViewTick<'_> {
    pub fn size_points(&self) -> Size {
        self.view.size
    }

    /// The view's size in pixels, each dimension rounded to the nearest.
    pub fn size_pixels(&self) -> [u32; 2] {
        self.view.size_pixels()
    }

    /// Pixels a point.
    pub fn scale(&self) -> f32 {
        self.view.scale
    }

    pub fn safe_area(&self) -> Insets {
        self.view.safe_area
    }

    /// The box of a named anchor, if the host supplies one.
    pub fn anchor(&self, name: &str) -> Option<Rect> {
        self.view
            .anchors
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, rect)| *rect)
    }

    /// Sets a look on an entity, in this view alone.
    pub fn look<L: Look>(&mut self, entity: Entity, value: L) {
        self.run.set(Owner::Entity(entity), value);
    }

    /// A look instance of this view alone, under a key.
    pub fn instance<K: Key + ?Sized>(&mut self, key: &K) -> Instance<'_> {
        self.run.instance(key)
    }

    /// Sets this view's camera for the tick. A run that sets none leaves the view
    /// without one.
    pub fn camera(&mut self, camera: Camera) {
        self.camera = Some(camera);
    }

    pub(crate) fn finish(self) -> (Run, Option<Camera>) {
        (self.run, self.camera)
    }
}
