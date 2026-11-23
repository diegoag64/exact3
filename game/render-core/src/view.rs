//! One view's camera at one phase, as the matrix its shaders are given. The look
//! report projects with the same matrix.

use exact_game_core::math::{tan, Lerp, Vec3};
use exact_game_core::{Camera, Lens};

/// An orthographic lens draws what lies within this many units of the camera's
/// plane, before it and behind it. `Lens::Orthographic` states no range.
pub const ORTHOGRAPHIC_DEPTH: f32 = 1000.0;

/// How one view sees the world at one phase: its size in pixels, and where a point
/// of the world lands on it.
///
/// It holds no world and no look: a producer is given the poses of its own records
/// beside it, and can project them and nothing else.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewMath {
    /// World to clip space, column by column. Depth is reversed: 1 nearest.
    matrix: [f32; 16],
    pixels: [u32; 2],
    phase: f32,
}

/// A lens between two, where both are of one kind; otherwise the lens now.
fn lens(now: Lens, before: Lens, phase: f32) -> Lens {
    match (before, now) {
        (Lens::Orthographic { height: a, .. }, Lens::Orthographic { height: b, .. }) => {
            Lens::orthographic(a.lerp(b, phase))
        }
        (
            Lens::Perspective {
                fov_y: a, near: c, ..
            },
            Lens::Perspective {
                fov_y: b, near: d, ..
            },
        ) => Lens::perspective(a.lerp(b, phase), c.lerp(d, phase)),
        _ => now,
    }
}

impl ViewMath {
    /// The view of a camera that was `before` at the tick before and is `now`, at
    /// a phase between them, on a view of `pixels`.
    pub(crate) fn new(
        now: &Camera,
        before: Option<&Camera>,
        pixels: [u32; 2],
        phase: f32,
    ) -> ViewMath {
        let before = before.unwrap_or(now);
        let pose = before.pose.lerp(now.pose, phase);
        let (t, q) = (pose.translation, pose.rotation);
        let (right, up, back) = (q.rotate(Vec3::X), q.rotate(Vec3::Y), q.rotate(Vec3::Z));
        let aspect = pixels[0] as f32 / pixels[1] as f32;
        // Each row of the matrix: the weights of a world point's x, y and z, and
        // the constant.
        let row = |axis: Vec3, scale: f32, constant: f32| {
            [
                axis.x * scale,
                axis.y * scale,
                axis.z * scale,
                constant - axis.dot(t) * scale,
            ]
        };
        let rows = match lens(now.lens, before.lens, phase) {
            Lens::Orthographic { height, .. } => {
                let half = height * 0.5;
                [
                    row(right, 1.0 / (half * aspect), 0.0),
                    row(up, 1.0 / half, 0.0),
                    row(back, 0.5 / ORTHOGRAPHIC_DEPTH, 0.5),
                    [0.0, 0.0, 0.0, 1.0],
                ]
            }
            Lens::Perspective { fov_y, near, .. } => {
                let f = 1.0 / tan(fov_y * 0.5);
                [
                    row(right, f / aspect, 0.0),
                    row(up, f, 0.0),
                    [0.0, 0.0, 0.0, near],
                    row(back, -1.0, 0.0),
                ]
            }
            other => {
                #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
                {
                    let _ = other;
                    panic!("E0001")
                }
                #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
                panic!("the renderer does not know the lens {other:?}: add its projection to `ViewMath::new`")
            }
        };
        let mut matrix = [0.0; 16];
        for (r, row) in rows.iter().enumerate() {
            for (c, value) in row.iter().enumerate() {
                matrix[c * 4 + r] = *value;
            }
        }
        ViewMath {
            matrix,
            pixels,
            phase,
        }
    }

    /// The view of a camera that stands still, on a target of `pixels`: what a
    /// schedule gives a pass that is drawn from a camera of its own.
    pub fn of(camera: &Camera, pixels: [u32; 2]) -> ViewMath {
        ViewMath::new(camera, None, pixels, 1.0)
    }

    /// The same view upside down (a seeded fault).
    pub(crate) fn mirrored(mut self, mirrored: bool) -> ViewMath {
        for column in 0..4 {
            self.matrix[column * 4 + 1] *= if mirrored { -1.0 } else { 1.0 };
        }
        self
    }

    /// The frame's phase between the last two presented ticks, in `0..=1`.
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// The view's size in pixels.
    pub fn size(&self) -> [u32; 2] {
        self.pixels
    }

    /// Where a point of the world lands: x and y in pixels from the view's top
    /// left, and its depth, 1 nearest and 0 farthest. `None` when the point is
    /// not in front of a perspective camera. A point outside the view's rectangle
    /// or its depth range is still returned.
    pub fn project(&self, world: Vec3) -> Option<[f32; 3]> {
        let m = &self.matrix;
        let clip = |r: usize| m[r] * world.x + m[4 + r] * world.y + m[8 + r] * world.z + m[12 + r];
        let w = clip(3);
        if w <= 0.0 {
            return None;
        }
        let (x, y, z) = (clip(0) / w, clip(1) / w, clip(2) / w);
        let [width, height] = self.pixels.map(|pixels| pixels as f32);
        Some([(x * 0.5 + 0.5) * width, (0.5 - y * 0.5) * height, z])
    }

    /// World to clip space, column by column. Depth is reversed: 1 nearest.
    pub fn matrix(&self) -> &[f32; 16] {
        &self.matrix
    }
}
