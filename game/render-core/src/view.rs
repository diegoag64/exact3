//! One view's camera at one phase, as the matrix its shaders are given. The look
//! report projects with the same matrix.

use crate::producer::PixelView;
use exact_game_core::math::{tan, Lerp, Vec3};
use exact_game_core::{Camera, Lens};

/// An orthographic lens draws what lies within this many units of the camera's
/// plane, before it and behind it. `Lens::Orthographic` states no range.
pub const ORTHOGRAPHIC_DEPTH: f32 = 1000.0;

fn round_ties_away(value: f32) -> f32 {
    if value < 0.0 {
        -(value.abs() + 0.5).floor()
    } else {
        (value + 0.5).floor()
    }
}

fn clip(m: &[f32; 16], p: Vec3, r: usize) -> f32 {
    m[r] * p.x + m[4 + r] * p.y + m[8 + r] * p.z + m[12 + r]
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PixelMath {
    virtual_size: [u32; 2],
    viewport: [u32; 4],
    camera: Vec3,
    snapping: bool,
}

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
    pixel: Option<PixelMath>,
}

/// A lens between two, where both are of one kind; otherwise the lens now.
fn lens(now: Lens, before: Lens, phase: f32) -> Lens {
    let shift = before.shift().lerp(now.shift(), phase);
    match (before, now) {
        (Lens::Orthographic { height: a, .. }, Lens::Orthographic { height: b, .. }) => {
            Lens::orthographic(a.lerp(b, phase)).with_shift(shift)
        }
        (
            Lens::Perspective {
                fov_y: a, near: c, ..
            },
            Lens::Perspective {
                fov_y: b, near: d, ..
            },
        ) => Lens::perspective(a.lerp(b, phase), c.lerp(d, phase)).with_shift(shift),
        _ => now,
    }
}

/// A camera between `before` and `now` at `phase`, as a view draws it.
pub(crate) fn camera_at(now: &Camera, before: Option<&Camera>, phase: f32) -> Camera {
    let before = before.unwrap_or(now);
    let lens = lens(now.lens, before.lens, phase);
    Camera::new(before.pose.lerp(now.pose, phase), lens)
}

impl ViewMath {
    /// The view of a camera that was `before` at the tick before and is `now`, at
    /// a phase between them, on a view of `pixels`.
    pub(crate) fn new<const FAULT: u8>(
        now: &Camera,
        before: Option<&Camera>,
        pixels: [u32; 2],
        phase: f32,
    ) -> ViewMath {
        Self::build::<FAULT, false>(now, before, pixels, phase, None)
    }

    pub(crate) fn new_pixel<const FAULT: u8>(
        now: &Camera,
        before: Option<&Camera>,
        surface: [u32; 2],
        phase: f32,
        pixel: Option<PixelView>,
    ) -> ViewMath {
        Self::build::<FAULT, true>(now, before, surface, phase, pixel)
    }

    fn build<const FAULT: u8, const PIXEL: bool>(
        now: &Camera,
        before: Option<&Camera>,
        surface: [u32; 2],
        phase: f32,
        pixel: Option<PixelView>,
    ) -> ViewMath {
        let pixel = if PIXEL { pixel } else { None };
        let before = before.unwrap_or(now);
        let validate = true;
        #[cfg(all(test, debug_assertions))]
        let validate = validate && FAULT != 4;
        if validate {
            now.lens.validate();
            before.lens.validate();
        }
        let mut pose = before.pose.lerp(now.pose, phase);
        let current_lens = lens(now.lens, before.lens, phase);
        if pixel.is_some_and(|p| p.snapping) {
            let Lens::Orthographic { height, .. } = current_lens else {
                crate::refusal::pixel_perspective();
            };
            let step = height / pixel.unwrap().virtual_size[1] as f32;
            pose.translation.x = round_ties_away(pose.translation.x / step) * step;
            pose.translation.y = round_ties_away(pose.translation.y / step) * step;
        }
        let (t, q) = (pose.translation, pose.rotation);
        let (right, up, back) = (q.rotate(Vec3::X), q.rotate(Vec3::Y), q.rotate(Vec3::Z));
        let pixels = pixel.map_or(surface, |p| p.virtual_size);
        let viewport = pixel.map_or([0, 0, surface[0], surface[1]], |p| p.viewport(surface));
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
        let rows = match current_lens {
            Lens::Orthographic { height, shift, .. } => {
                let half = height * 0.5;
                let zero = |v: f32| {
                    #[cfg(all(test, debug_assertions))]
                    if FAULT == 3 {
                        return v;
                    }
                    if v == 0. {
                        0.
                    } else {
                        v
                    }
                };
                [
                    row(right, 1.0 / (half * aspect), zero(shift.x)),
                    row(up, 1.0 / half, zero(shift.y)),
                    row(back, 0.5 / ORTHOGRAPHIC_DEPTH, 0.5),
                    [0.0, 0.0, 0.0, 1.0],
                ]
            }
            Lens::Perspective {
                fov_y, near, shift, ..
            } => {
                let f = 1.0 / tan(fov_y * 0.5);
                let (mut x, mut y, w) = (
                    row(right, f / aspect, 0.0),
                    row(up, f, 0.0),
                    row(back, -1.0, 0.0),
                );
                for i in 0..4 {
                    let depth = w[i];
                    #[cfg(all(test, debug_assertions))]
                    let depth = if FAULT == 1 {
                        if i == 3 {
                            1.
                        } else {
                            0.
                        }
                    } else {
                        depth
                    };
                    let add_zero = false;
                    #[cfg(all(test, debug_assertions))]
                    let add_zero = add_zero || FAULT == 2;
                    if shift.x != 0.0 || add_zero {
                        x[i] += shift.x * depth;
                    }
                    if shift.y != 0.0 || add_zero {
                        y[i] += shift.y * depth;
                    }
                }
                [x, y, [0.0, 0.0, 0.0, near], w]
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
            pixels: surface,
            phase,
            pixel: PIXEL.then_some(PixelMath {
                virtual_size: pixels,
                viewport,
                camera: t,
                snapping: pixel.is_some_and(|p| p.snapping),
            }),
        }
    }

    /// The view of a camera that stands still, on a target of `pixels`: what a
    /// schedule gives a pass that is drawn from a camera of its own.
    pub fn of(camera: &Camera, pixels: [u32; 2]) -> ViewMath {
        ViewMath::new::<0>(camera, None, pixels, 1.0)
    }

    /// Perspective from signed plane slopes [left, right, down, up] at unit
    /// distance. The optical center and angular aspect come from the lens,
    /// independently of the texture size. Depth is near / distance.
    pub fn frustum(
        pose: exact_game_core::math::Pose,
        slopes: [f32; 4],
        near: f32,
        pixels: [u32; 2],
    ) -> Option<Self> {
        let [l, r, b, t] = slopes;
        let q = pose.rotation;
        if pixels.contains(&0)
            || !near.is_finite()
            || near <= 0.0
            || !slopes.iter().all(|s| s.is_finite())
            || l >= r
            || b >= t
            || !q.dot(q).is_finite()
            || (q.dot(q) - 1.0).abs() >= 0.01
        {
            return None;
        }
        let q = q.normalize();
        let w = -q.rotate(Vec3::Z);
        let x = (q.rotate(Vec3::X) * 2.0 - w * (r + l)) / (r - l);
        let y = (q.rotate(Vec3::Y) * 2.0 - w * (t + b)) / (t - b);
        let p = pose.translation;
        let matrix = [
            x.x,
            y.x,
            0.,
            w.x,
            x.y,
            y.y,
            0.,
            w.y,
            x.z,
            y.z,
            0.,
            w.z,
            -x.dot(p),
            -y.dot(p),
            near,
            -w.dot(p),
        ];
        matrix.iter().all(|v| v.is_finite()).then_some(Self {
            matrix,
            pixels,
            phase: 1.0,
            pixel: None,
        })
    }

    /// Logical-point screen-space projection for `"post.hud"` reporting (`LLP 1232.005 D2`).
    pub(crate) fn screen(pixels: [u32; 2], scale: f32, phase: f32) -> ViewMath {
        ViewMath {
            matrix: crate::schedule::screen_matrix(pixels, scale),
            pixels,
            phase,
            pixel: None,
        }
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

    #[doc(hidden)]
    pub fn viewport(&self) -> [u32; 4] {
        self.pixel
            .map_or([0, 0, self.pixels[0], self.pixels[1]], |p| p.viewport)
    }
    pub(crate) fn virtual_size(&self) -> [u32; 2] {
        self.pixel.map_or(self.pixels, |p| p.virtual_size)
    }

    /// Where a point of the world lands: x and y in pixels from the view's top
    /// left, and its depth, 1 nearest and 0 farthest. `None` when the point is
    /// not in front of a perspective camera. A point outside the view's rectangle
    /// or its depth range is still returned.
    #[inline(never)]
    pub fn project(&self, world: Vec3) -> Option<[f32; 3]> {
        let m = &self.matrix;
        let w = clip(m, world, 3);
        if w <= 0.0 {
            return None;
        }
        let (x, y, z) = (
            clip(m, world, 0) / w,
            clip(m, world, 1) / w,
            clip(m, world, 2) / w,
        );
        let (vx, vy, vw, vh) = match self.pixel {
            Some(p) => (
                p.viewport[0] as f32,
                p.viewport[1] as f32,
                p.viewport[2] as f32,
                p.viewport[3] as f32,
            ),
            None => (0.0, 0.0, self.pixels[0] as f32, self.pixels[1] as f32),
        };
        Some([vx + (x * 0.5 + 0.5) * vw, vy + (0.5 - y * 0.5) * vh, z])
    }

    /// Projects a 2D point with camera parallax and optional virtual-pixel snapping.
    pub fn project_2d(
        &self,
        world: Vec3,
        anchor: Vec3,
        factor: f32,
        snap: bool,
        virtual_pixels: bool,
    ) -> Option<[f32; 3]> {
        let (surface, virtual_point) = self.project_2d_pair(world, anchor, factor, snap)?;
        Some(if virtual_pixels {
            virtual_point
        } else {
            surface
        })
    }

    /// Projects once and returns the same point in surface and virtual pixels.
    pub fn project_2d_pair(
        &self,
        mut world: Vec3,
        mut anchor: Vec3,
        factor: f32,
        snap: bool,
    ) -> Option<([f32; 3], [f32; 3])> {
        let camera = self.camera_translation();
        world.x += camera.x * (1.0 - factor);
        world.y += camera.y * (1.0 - factor);
        anchor.x += camera.x * (1.0 - factor);
        anchor.y += camera.y * (1.0 - factor);
        let m = &self.matrix;
        let w = clip(m, world, 3);
        if w <= 0.0 {
            return None;
        }
        let (x, y, z) = (
            clip(m, world, 0) / w,
            clip(m, world, 1) / w,
            clip(m, world, 2) / w,
        );
        let vs = self.virtual_size();
        let (width, height) = (vs[0] as f32, vs[1] as f32);
        let mut point = [(x * 0.5 + 0.5) * width, (0.5 - y * 0.5) * height, z];
        if snap && self.snapping() {
            let ax = clip(m, anchor, 0) / w;
            let ay = clip(m, anchor, 1) / w;
            let at = [(ax * 0.5 + 0.5) * width, (0.5 - ay * 0.5) * height];
            point[0] += round_ties_away(at[0]) - at[0];
            point[1] += round_ties_away(at[1]) - at[1];
        }
        let virtual_point = point;
        let vp = self.viewport();
        let (vx, vy, vw, vh) = (vp[0] as f32, vp[1] as f32, vp[2] as f32, vp[3] as f32);
        point[0] = vx + point[0] * vw / width;
        point[1] = vy + point[1] * vh / height;
        Some((point, virtual_point))
    }

    /// World to clip space, column by column. Depth is reversed: 1 nearest.
    pub fn matrix(&self) -> &[f32; 16] {
        &self.matrix
    }

    /// The interpolated world-space camera translation.
    pub fn camera_translation(&self) -> Vec3 {
        self.pixel.map_or(Vec3::ZERO, |p| p.camera)
    }

    #[doc(hidden)]
    pub fn snapping(&self) -> bool {
        self.pixel.is_some_and(|p| p.snapping)
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use exact_game_core::math::{Pose, Vec2};

    fn shift_check(world_offset: bool) {
        for lens in [Lens::orthographic(10.), Lens::perspective(1., 0.1)] {
            let now = Camera::new(Pose::IDENTITY, lens.with_shift(Vec2::new(0.2, -0.3)));
            let before = Camera::new(Pose::IDENTITY, lens);
            let plain = ViewMath::of(&before, [800, 600]);
            for phase in [0., 0.5, 1.] {
                let shifted = if world_offset {
                    ViewMath::new::<1>(&now, Some(&before), [800, 600], phase)
                } else {
                    ViewMath::new::<0>(&now, Some(&before), [800, 600], phase)
                };
                for z in [-10., -80.] {
                    let p = Vec3::new(1., 2., z);
                    let a = plain.project(p).unwrap();
                    let b = shifted.project(p).unwrap();
                    assert!(
                        (b[0] - a[0] - 80. * phase).abs() < 0.0001,
                        "shift is independent of depth"
                    );
                    assert!(
                        (b[1] - a[1] - 90. * phase).abs() < 0.0001,
                        "shift is independent of depth"
                    );
                }
            }
        }
    }
    #[test]
    fn lens_shift_interpolates_without_parallax() {
        shift_check(false);
    }
    #[test]
    fn seeded_shift_as_world_offset_is_refused() {
        shift_check(false);
        assert!(std::panic::catch_unwind(|| shift_check(true)).is_err());
    }
}

#[cfg(test)]
mod zero_shift_tests {
    use super::*;
    use exact_game_core::math::{Pose, Quat};
    fn unshifted(camera: Camera) -> [f32; 16] {
        let pose = camera.pose.lerp(camera.pose, 1.);
        let q = pose.rotation;
        let t = pose.translation;
        let row = |v: Vec3, scale: f32, c: f32| {
            [v.x * scale, v.y * scale, v.z * scale, c - v.dot(t) * scale]
        };
        let rows = match camera.lens {
            Lens::Orthographic { height, .. } => [
                row(q.rotate(Vec3::X), 2. / height, 0.),
                row(q.rotate(Vec3::Y), 2. / height, 0.),
                row(q.rotate(Vec3::Z), 0.5 / ORTHOGRAPHIC_DEPTH, 0.5),
                [0., 0., 0., 1.],
            ],
            Lens::Perspective { fov_y, near, .. } => {
                let f = 1. / tan(fov_y * 0.5);
                [
                    row(q.rotate(Vec3::X), f, 0.),
                    row(q.rotate(Vec3::Y), f, 0.),
                    [0., 0., 0., near],
                    row(q.rotate(Vec3::Z), -1., 0.),
                ]
            }
            _ => unreachable!(),
        };
        std::array::from_fn(|i| rows[i % 4][i / 4])
    }
    fn check(mut project: impl FnMut(&Camera) -> ViewMath) {
        let mut state = 1u64;
        let mut random = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((state >> 40) as f32 / 16777216.0) * 2. - 1.
        };
        for i in 0..4096 {
            let rotation = if i == 0 {
                Quat {
                    x: 1.,
                    y: 0.,
                    z: -1e-20,
                    w: 1e-20,
                }
            } else {
                Quat {
                    x: random(),
                    y: random(),
                    z: random(),
                    w: random(),
                }
                .unit()
            };
            let pose = Pose {
                rotation,
                ..Pose::IDENTITY
            };
            for lens in [Lens::orthographic(10.), Lens::perspective(3.1415925, 0.1)] {
                let camera = Camera::new(pose, lens);
                assert_eq!(
                    project(&camera).matrix.map(f32::to_bits),
                    unshifted(camera).map(f32::to_bits),
                    "zero shift preserves every projection bit"
                );
            }
        }
    }
    #[test]
    fn zero_shift_preserves_projection_bits_including_negative_zero() {
        check(|c| ViewMath::of(c, [100, 100]));
    }
    #[test]
    #[cfg(debug_assertions)]
    fn seeded_zero_addition_is_refused() {
        assert!(std::panic::catch_unwind(|| check(|c| ViewMath::new::<2>(
            c,
            None,
            [100, 100],
            1.
        )))
        .is_err());
    }
}

#[cfg(test)]
mod confirmation_tests {
    use super::*;
    use exact_game_core::math::{Pose, Vec2};
    fn zeros<const FAULT: u8>() {
        let mut random = 1u64;
        for i in 0..4096 {
            let mut component = || {
                random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
                ((random >> 40) as f32 / 16777216.) * 2. - 1.
            };
            let pose = Pose {
                rotation: if i == 0 {
                    exact_game_core::math::Quat::IDENTITY
                } else {
                    exact_game_core::math::Quat {
                        x: component(),
                        y: component(),
                        z: component(),
                        w: component(),
                    }
                    .unit()
                },
                ..Pose::IDENTITY
            };
            for now in [Lens::orthographic(10.), Lens::perspective(1., 0.1)] {
                for before in [Lens::orthographic(10.), Lens::perspective(1., 0.1)] {
                    for x in [0., -0.] {
                        for y in [0., -0.] {
                            for bx in [0., -0.] {
                                for by in [0., -0.] {
                                    for phase in [0., 0.5, 1.] {
                                        let camera = |lens| Camera::new(pose, lens);
                                        let plain = ViewMath::new::<0>(
                                            &camera(now),
                                            Some(&camera(before)),
                                            [100, 100],
                                            phase,
                                        );
                                        let shifted = ViewMath::new::<FAULT>(
                                            &camera(now.with_shift(Vec2::new(x, y))),
                                            Some(&camera(before.with_shift(Vec2::new(bx, by)))),
                                            [100, 100],
                                            phase,
                                        );
                                        assert_eq!(
                                            shifted.matrix.map(f32::to_bits),
                                            plain.matrix.map(f32::to_bits),
                                            "zero shift keeps every bit"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn both_zero_signs_across_lens_kinds_and_phases() {
        zeros::<0>();
    }
    #[test]
    #[cfg(debug_assertions)]
    fn seeded_signed_zero_is_refused() {
        assert!(std::panic::catch_unwind(zeros::<3>).is_err());
    }
    #[test]
    #[cfg(debug_assertions)]
    fn seeded_skipped_input_validation_is_refused() {
        assert!(std::panic::catch_unwind(invalid::<4>).is_err());
    }
    fn invalid<const FAULT: u8>() {
        for good_lens in [Lens::orthographic(10.), Lens::perspective(1., 0.1)] {
            for old in [false, true] {
                let good = Camera::new(Pose::IDENTITY, good_lens);
                for field in 0..7 {
                    let lens = if field < 3 {
                        Lens::orthographic(10.)
                    } else {
                        Lens::perspective(1., 0.1)
                    };
                    let mut bad = Camera::new(Pose::IDENTITY, lens);
                    match &mut bad.lens {
                        Lens::Orthographic { height, shift, .. } => match field {
                            0 => *height = f32::NAN,
                            1 => shift.x = f32::NAN,
                            _ => shift.y = f32::NAN,
                        },
                        Lens::Perspective {
                            fov_y, near, shift, ..
                        } => match field {
                            3 => *fov_y = f32::NAN,
                            4 => *near = f32::NAN,
                            5 => shift.x = f32::NAN,
                            _ => shift.y = f32::NAN,
                        },
                        _ => unreachable!(),
                    }
                    for phase in [0., 0.5, 1.] {
                        let (a, b) = if old { (&good, &bad) } else { (&bad, &good) };
                        assert!(
                            std::panic::catch_unwind(|| ViewMath::new::<FAULT>(
                                a,
                                Some(b),
                                [100, 100],
                                phase
                            ))
                            .is_err(),
                            "invalid interpolation input accepted"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn both_interpolation_inputs_are_validated_before_projection() {
        invalid::<0>();
    }
}
