//! A box never leaves out a point of what it bounds, and is no larger than the
//! `f32` corners that hold it: over random poses, matrices that shear and
//! offsets, every corner of the turned box, computed here in `f64` by the
//! arithmetic `Quat::rotate` states, is inside the box `Aabb::of_offset` gives,
//! and the neighbouring `f32` inward of each face leaves one out. An exact
//! corner is kept: a point, an unturned box, a box rebuilt from its own corners
//! and a point at the greatest `f32`.

use super::*;

/// `v` turned by `q` as `Quat::rotate` turns it, in `f64`, corner by corner.
fn turn(q: Quat, v: [f64; 3]) -> [f64; 3] {
    let u = [q.x, q.y, q.z].map(f64::from);
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let t = cross(u, v).map(|x| 2.0 * x);
    let c = cross(u, t);
    [0, 1, 2].map(|i| v[i] + f64::from(q.w) * t[i] + c[i])
}

/// The first corner left out, over 4,000 random boxes, of the box `place`
/// gives, or the first face that the neighbouring `f32` inward would still hold.
fn corners(place: impl Fn(&Pose, Option<&[[f32; 4]; 4]>, Vec3, Vec3) -> Aabb) -> Check {
    let mut rng = Rng(77);
    for n in 0..4_000 {
        let mut pose = rng.pose(if n % 3 == 0 { 3.0e4 } else { 24.0 }, false);
        pose.rotation = rng.rotation();
        let (half, offset) = (
            rng.half(),
            rng.point(2.0, false) * f32::from(u8::from(n % 2 == 0)),
        );
        let matrix = (n % 5 == 0).then(|| {
            let mut m = [[0.0f32; 4]; 4];
            for (j, column) in m.iter_mut().enumerate() {
                for c in column.iter_mut().take(3) {
                    *c = rng.range(-2.0, 2.0);
                }
                column[3] = f32::from(u8::from(j == 3));
            }
            m[3][..3].copy_from_slice(&[
                pose.translation.x,
                pose.translation.y,
                pose.translation.z,
            ]);
            m
        });
        let b = place(&pose, matrix.as_ref(), offset, half);
        let s = [pose.scale.x, pose.scale.y, pose.scale.z].map(f64::from);
        let (mut least, mut most) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for corner in 0..8 {
            let sign = |j: usize| if corner >> j & 1 == 1 { 1.0 } else { -1.0 };
            let o = [offset.x, offset.y, offset.z].map(f64::from);
            let h = [half.x, half.y, half.z].map(f64::from);
            let local = [0, 1, 2].map(|j| o[j] + sign(j) * h[j]);
            let at = match &matrix {
                Some(m) => [0, 1, 2].map(|i| {
                    (0..4)
                        .map(|j| f64::from(m[j][i]) * if j < 3 { local[j] } else { 1.0 })
                        .sum()
                }),
                None => {
                    let turned = turn(pose.rotation, [0, 1, 2].map(|j| local[j] * s[j]));
                    let t = [pose.translation.x, pose.translation.y, pose.translation.z];
                    [0, 1, 2].map(|i| f64::from(t[i]) + turned[i])
                }
            };
            let (lo, hi) = ([b.min.x, b.min.y, b.min.z], [b.max.x, b.max.y, b.max.z]);
            let inside = (0..3).all(|i| f64::from(lo[i]) <= at[i] && at[i] <= f64::from(hi[i]));
            ensure!(
                inside,
                "box {n}: the corner {at:?} of the box of half extents {half:?} about {offset:?} \
                 at {pose:?} (matrix {matrix:?}) is outside its bounds {b:?}"
            );
            for i in 0..3 {
                least[i] = least[i].min(at[i]);
                most[i] = most[i].max(at[i]);
            }
        }
        let (lo, hi) = ([b.min.x, b.min.y, b.min.z], [b.max.x, b.max.y, b.max.z]);
        let tight = (0..3).all(|i| {
            f64::from(lo[i].next_up()) > least[i] && f64::from(hi[i].next_down()) < most[i]
        });
        ensure!(
            tight,
            "box {n}: {b:?} is not the smallest f32 box that holds the corners from {least:?} \
             to {most:?}"
        );
    }
    Ok(())
}

#[test]
fn a_box_holds_every_corner_of_what_it_bounds() {
    corners(Aabb::of_offset).unwrap();
}

#[test]
fn seeded_corners_rounded_to_the_nearest_are_refused() {
    refused(
        corners(|p, m, o, h| Aabb::placed(p, m, o, h, Round::Nearest)),
        "is outside its bounds",
    );
}

#[test]
fn seeded_corners_padded_past_the_box_are_refused() {
    refused(
        corners(|p, m, o, h| Aabb::placed(p, m, o, h, Round::Padded)),
        "is not the smallest",
    );
}

/// A box placed at `at`, unturned, of half extents `half`.
fn placed(at: Vec3, half: Vec3, round: Round) -> Aabb {
    let pose = Pose {
        translation: at,
        ..Pose::IDENTITY
    };
    Aabb::placed(&pose, None, Vec3::ZERO, half, round)
}

/// Exact corners kept: a point on a cell's edge is that point; an unturned box
/// of half extent one at the origin is `[-1, 1]`; a box rebuilt 1,000 times
/// from its own corners is the same box; a point at the greatest `f32`, or the
/// least, is that point.
fn exact(round: Round) -> Check {
    let point = placed(Vec3::new(4.0, 0.0, 0.0), Vec3::ZERO, round);
    ensure!(
        point.min.x == 4.0 && point.max.x == 4.0,
        "a point at 4 is the box {point:?}"
    );
    let unit = placed(Vec3::ZERO, Vec3::ONE, round);
    ensure!(
        unit.min == -Vec3::ONE && unit.max == Vec3::ONE,
        "a box of half extent one at the origin is {unit:?}"
    );
    for start in [
        unit,
        placed(
            Vec3::new(3.25, -7.5, 1e3),
            Vec3::new(0.75, 2.0, 0.125),
            round,
        ),
    ] {
        let mut b = start;
        for n in 0..1_000 {
            let (at, half) = ((b.min + b.max) * 0.5, (b.max - b.min) * 0.5);
            b = placed(at, half, round);
            ensure!(
                b == start,
                "rebuilt {n} times from its corners, {start:?} is {b:?}"
            );
        }
    }
    for x in [f32::MAX, -f32::MAX] {
        let far = placed(Vec3::new(x, 0.0, 0.0), Vec3::ZERO, round);
        ensure!(
            far.min.x == x && far.max.x == x,
            "a point at {x} is the box {far:?}"
        );
    }
    Ok(())
}

#[test]
fn exact_corners_are_kept() {
    exact(Round::Outward).unwrap();
}

#[test]
fn seeded_exact_corners_padded_are_refused() {
    refused(exact(Round::Padded), "a point at 4 is the box");
}

/// A grid of four-unit cells.
pub struct Four;

impl Grid for Four {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 8;
}

/// A point on a cell's edge at 4, and with `far`, points at the greatest and
/// least `f32`.
pub struct Edge;

const EDGES: [f32; 3] = [4.0, f32::MAX, -f32::MAX];

impl Game for Edge {
    type Args = bool;
    fn registration() -> Registration {
        meter::register::<Four>(Registration::new())
    }
    fn setup(w: &mut World, far: &bool) {
        for &x in &EDGES[..if *far { 3 } else { 1 }] {
            let at = Pose {
                translation: Vec3::new(x, 0.0, 0.0),
                ..Pose::IDENTITY
            };
            w.spawn((Transform(at), Extent { half: Vec3::ZERO }));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &bool) {}
}

/// Through the index: the refresh keeps every point; the point at 4 on a grid
/// of four is in one cell, and the others in the coarse list, so the build
/// edits one set for each point; each point is found where it is.
fn edge(far: bool, seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Edge>(far, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| -> Check {
        meter::reset_work(w);
        if let Some(why) = panics(|| {
            spatial::of(w);
        }) {
            return Err(format!("the refresh refused the points: {why}"));
        }
        let (edits, all) = (
            meter::work(w).cell_edits,
            w.query::<&Extent>().iter().count(),
        );
        ensure!(
            !cfg!(debug_assertions) || edits == all as u64,
            "the {all} points were put in {edits} cells and lists, one each"
        );
        let all: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
        for (e, x) in all.iter().zip(EDGES) {
            let found = spatial::of(w).within(Vec3::new(x, 0.0, 0.0), 0.0, Filter::ALL);
            ensure!(found == [*e], "at {x}, within 0 finds {found:?}");
        }
        Ok(())
    })
}

#[test]
fn a_point_on_an_edge_is_in_one_cell_and_the_greatest_f32_is_kept() {
    edge(false, &[]).unwrap();
    edge(true, &[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_padded_boxes_in_the_index_are_refused() {
    refused(
        edge(false, &[Seed::PaddedBoxes]),
        "cells and lists, one each",
    );
    refused(
        edge(true, &[Seed::PaddedBoxes]),
        "the refresh refused the points",
    );
}

/// The tests' grid, with offsets registered.
pub struct TwoOffsets;

impl Grid for TwoOffsets {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 8;
    const OFFSETS: bool = true;
}

/// An entity whose box is about a point off its origin, turned a quarter about
/// `z`, and one about its origin.
pub struct Off;

impl Game for Off {
    type Args = ();
    fn registration() -> Registration {
        meter::register::<TwoOffsets>(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        let turned = Pose {
            rotation: Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2),
            ..Pose::IDENTITY
        };
        let half = Extent {
            half: Vec3::splat(0.5),
        };
        w.spawn((
            Transform(turned),
            half,
            spatial::Offset(Vec3::new(10.0, 0.0, 0.0)),
        ));
        w.spawn((Transform(Pose::IDENTITY), half));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The box of an entity with an offset is about that point, turned and placed
/// by its pose; and an offset changed alone moves it at the next refresh.
fn offset(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Off>((), 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| -> Check {
        let all: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
        let near = |w: &mut World, p: Vec3| spatial::of(w).within(p, 0.75, Filter::ALL);
        let (there, here) = (near(w, Vec3::new(0.0, 10.0, 0.0)), near(w, Vec3::ZERO));
        ensure!(
            there == all[..1] && here == all[1..],
            "the box about the offset is found {there:?} at (0, 10, 0) and {here:?} at the origin"
        );
        w.insert(all[0], spatial::Offset(Vec3::new(0.0, -4.0, 0.0)));
        let moved = near(w, Vec3::new(4.0, 0.0, 0.0));
        ensure!(
            moved == all[..1],
            "after its offset changed alone, the box is found {moved:?} at (4, 0, 0)"
        );
        ensure!(
            Spatial::rebuilt_equals(w),
            "the index differs from a rebuild"
        );
        Ok(())
    })
}

#[test]
fn a_box_about_an_offset_is_placed_there() {
    offset(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_offset_ignored_is_refused() {
    refused(offset(&[Seed::OffsetIgnored]), "the box about the offset");
}
