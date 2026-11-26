//! A heightfield as a source: a ray down and a ball swept down meet the
//! surface its samples make, cut along each cell's stated diagonal, at points
//! off the grid's lines, across a cell's diagonal, and on a slope; and a query
//! names its owner and the cell.

#[cfg(debug_assertions)]
use super::refused;
use super::{Check, Two};
use exact_game_collide::Source;
use exact_game_collide::{self as collide, Cast, Changes, Filter, Heightfield, Ray, Seed, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;

struct Empty;
impl Game for Empty {
    type Args = ();
    fn registration() -> Registration {
        collide::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Transform(Pose::IDENTITY),));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// A slope rising a quarter in `x` and a half in `z`, then a saddle a cell
/// wide, whose height across each cell depends on the diagonal it is cut by.
fn height([i, j]: [i32; 2]) -> f32 {
    let slope = 0.25 * i as f32 + 0.5 * j as f32;
    match (i, j) {
        (4..=5, 4..=5) => slope + 0.5 * (i - 4) as f32 * (j - 4) as f32,
        _ => slope,
    }
}

/// The surface at `(x, z)` by the rule the heightfield states: the cell's
/// triangle from `[i, j]` through `[i + 1, j]` to `[i + 1, j + 1]` where `x`
/// is past `z` within the cell, and the other otherwise; its height and its
/// upward unit normal.
fn surface(x: f32, z: f32) -> (f32, Vec3) {
    let (i, j) = (x.floor() as i32, z.floor() as i32);
    let (fx, fz) = (x - i as f32, z - j as f32);
    let h = |a, b| height([i + a, j + b]);
    let (dx, dz) = match fx >= fz {
        true => (h(1, 0) - h(0, 0), h(1, 1) - h(1, 0)),
        false => (h(1, 1) - h(0, 1), h(0, 1) - h(0, 0)),
    };
    let y = h(0, 0) + fx * dx + fz * dz;
    (y, Vec3::new(-dx, 1.0, -dz).normalize_or_zero())
}

/// Points off the lines of the grid on the slope, and on either side of the
/// saddle cell's diagonal, at least a tenth from any line.
const POINTS: [(f32, f32); 6] = [
    (0.3, 0.7),
    (2.6, -3.2),
    (-5.45, 1.15),
    (4.7, 4.25),
    (4.25, 4.7),
    (5.15, 4.6),
];

fn field(owner: Entity, seeds: &[Seed]) -> Heightfield<fn([i32; 2]) -> f32> {
    let f: fn([i32; 2]) -> f32 = height;
    Heightfield::new(owner, 1, Vec3::ZERO, 1.0, [-8, -8], [8, 8], f).seeded(seeds)
}

/// Each point's ray down and ball swept down against the surface.
fn agree(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Empty>((), 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    let owner = Entity {
        index: 0,
        generation: 0,
    };
    let hf = field(owner, seeds);
    sim.edit(|w| {
        let sources: [&dyn Source; 1] = [&hf];
        let view = collide::among(w, &sources);
        for (x, z) in POINTS {
            let (y, n) = surface(x, z);
            let ray = Ray {
                origin: Vec3::new(x, 20.0, z),
                direction: Vec3::new(0.0, -1.0, 0.0),
                max: 40.0,
                filter: Filter::ALL,
            };
            let hit = view.raycast(&ray).ok_or("the ray met nothing")?;
            let met = 20.0 - hit.distance;
            let cell = [x.floor() as i32, z.floor() as i32];
            ensure!(
                (met - y).abs() < 1e-4
                    && hit.entity == owner
                    && hit.part == Some(collide::Part::cell(cell)),
                "a ray down at ({x}, {z}) met {hit:?} at height {met}, not the surface's {y} \
                 in the cell {cell:?}"
            );
            ensure!(
                (hit.normal - n).length() < 1e-4,
                "a ray down at ({x}, {z}) met a normal {:?}, not the surface's {n:?}",
                hit.normal
            );
            let r = 0.05;
            let cast = Cast {
                shape: Shape::Sphere { radius: r },
                pose: Pose {
                    translation: Vec3::new(x, 20.0, z),
                    ..Pose::IDENTITY
                },
                motion: Vec3::new(0.0, -40.0, 0.0),
                filter: Filter::ALL,
            };
            let hit = view.sweep(&cast).ok_or("the ball met nothing")?;
            let centre = 20.0 - hit.distance;
            let want = y + r / n.y;
            ensure!(
                (centre - want).abs() < 1e-3,
                "a ball swept down at ({x}, {z}) stopped at height {centre}, not the \
                 surface's {want}"
            );
        }
        Ok(())
    })
}

#[test]
fn a_ray_and_a_sweep_meet_the_surface_off_the_grid_and_across_a_diagonal() {
    agree(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_the_other_diagonal_is_refused() {
    refused(agree(&[Seed::OtherDiagonal]), "not the surface's");
}

/// A box placed through the slope overlaps it, and one above does not; the
/// first sight of a heightfield reports that it may have changed anywhere, and
/// none after.
#[test]
fn an_overlap_and_what_changed() {
    let hf = field(Entity::default(), &[]);
    let (y, _) = surface(1.5, 1.5);
    let at = |dy: f32| {
        let pose = Pose {
            translation: Vec3::new(1.5, y + dy, 1.5),
            ..Pose::IDENTITY
        };
        let half = Vec3::splat(0.25);
        collide::Placed::new(&Shape::Box { half }, Vec3::ZERO, &pose).unwrap()
    };
    assert!(hf.overlaps(&at(0.0)) && !hf.overlaps(&at(1.0)));
    let mut seen = None;
    let mut boxes = 0;
    assert!(!hf.changes(&mut seen, &mut |_, _, _| boxes += 1));
    assert!(hf.changes(&mut seen, &mut |_, _, _| boxes += 1));
    assert_eq!(boxes, 0);
}

/// A flat patch of one cell, from `[0, 0]` to `[1, 1]`: a ray down and a point
/// swept down meet it on each of its edges and at each corner, its outer ones
/// among them, and miss it a hundredth outside.
fn edges(field: &Heightfield<fn([i32; 2]) -> f32>) -> Check {
    let mut sim = Sim::new::<Empty>((), 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    sim.edit(|w| {
        let sources: [&dyn Source; 1] = [field];
        let view = collide::among(w, &sources);
        let on = [
            (1.0, 0.5),
            (0.5, 1.0),
            (1.0, 1.0),
            (0.0, 0.0),
            (0.0, 1.0),
            (1.0, 0.0),
        ];
        let off = [(1.01, 0.5), (0.5, 1.01), (-0.01, 0.5), (1.01, 1.01)];
        for (x, z, meets) in on
            .map(|(x, z)| (x, z, true))
            .into_iter()
            .chain(off.map(|(x, z)| (x, z, false)))
        {
            let ray = Ray {
                origin: Vec3::new(x, 1.0, z),
                direction: Vec3::new(0.0, -1.0, 0.0),
                max: 2.0,
                filter: Filter::ALL,
            };
            let cast = Cast {
                shape: Shape::Box { half: Vec3::ZERO },
                pose: Pose {
                    translation: ray.origin,
                    ..Pose::IDENTITY
                },
                motion: Vec3::new(0.0, -2.0, 0.0),
                filter: Filter::ALL,
            };
            let (ray, swept) = (view.raycast(&ray), view.sweep(&cast));
            let met = |h: Option<collide::Hit>| h.is_some_and(|h| (h.distance - 1.0).abs() < 1e-5);
            ensure!(
                met(ray) == meets && met(swept) == meets && ray.is_some() == meets,
                "down at ({x}, {z}) a ray met {ray:?} and a point {swept:?}; it should {}meet \
                 the patch",
                if meets { "" } else { "not " }
            );
        }
        Ok(())
    })
}

fn patch(seeds: &[Seed]) -> Heightfield<fn([i32; 2]) -> f32> {
    let flat: fn([i32; 2]) -> f32 = |_| 0.0;
    Heightfield::new(Entity::default(), 1, Vec3::ZERO, 1.0, [0, 0], [1, 1], flat).seeded(seeds)
}

#[test]
fn a_ray_and_a_point_meet_a_patch_on_its_outer_edges_and_corners() {
    edges(&patch(&[])).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_cells_an_open_span_reaches_are_refused() {
    refused(edges(&patch(&[Seed::CellsOpen])), "should meet");
}

/// A flat heightfield of spacing one whose cells on one axis run from `min`
/// to before `max`, and on the other over `[0, 1)`.
fn strip(
    origin: Vec3,
    axis: usize,
    [min, max]: [i32; 2],
    seeds: &[Seed],
) -> Heightfield<fn([i32; 2]) -> f32> {
    let flat: fn([i32; 2]) -> f32 = |_| 0.0;
    let (mut lo, mut hi) = ([0, 0], [1, 1]);
    (lo[axis], hi[axis]) = (min, max);
    Heightfield::new(Entity::default(), 1, origin, 1.0, lo, hi, flat).seeded(seeds)
}

/// An overlap, a ray down and a ball swept down at `(x, z)`: whether each met
/// the field.
pub(super) fn met<H: Fn([i32; 2]) -> f32>(
    field: &Heightfield<H>,
    x: f32,
    z: f32,
) -> Result<[bool; 3], String> {
    let mut sim = Sim::new::<Empty>((), 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    Ok(sim.edit(|w| {
        let sources: [&dyn Source; 1] = [field];
        let view = collide::among(w, &sources);
        let pose = |y| Pose {
            translation: Vec3::new(x, y, z),
            ..Pose::IDENTITY
        };
        let ball = Shape::Sphere { radius: 0.1 };
        let probe = collide::Probe {
            shape: ball,
            pose: pose(0.0),
            filter: Filter::ALL,
        };
        let ray = Ray {
            origin: Vec3::new(x, 1.0, z),
            direction: Vec3::new(0.0, -1.0, 0.0),
            max: 2.0,
            filter: Filter::ALL,
        };
        let cast = Cast {
            shape: ball,
            pose: pose(1.0),
            motion: Vec3::new(0.0, -2.0, 0.0),
            filter: Filter::ALL,
        };
        [
            !view.overlap(&probe).is_empty(),
            view.raycast(&ray).is_some(),
            view.sweep(&cast).is_some(),
        ]
    }))
}

/// An empty range of cells at the least coordinate, on either axis, and at the
/// greatest, holds nothing an overlap, a ray or a sweep meets, where the cell
/// at it would lie from zero to one; the one cell from the least coordinate is
/// met by each.
fn empty_ends(seeds: &[Seed]) -> Check {
    const LEAST: f32 = 2_147_483_648.0;
    let (min, max) = (i32::MIN, i32::MAX);
    let cases = [
        (Vec3::new(LEAST, 0.0, 0.0), 0, [min, min], (0.5, 0.5), false),
        (Vec3::new(0.0, 0.0, LEAST), 1, [min, min], (0.5, 0.5), false),
        (
            Vec3::new(-LEAST, 0.0, 0.0),
            0,
            [max, max],
            (-0.5, 0.5),
            false,
        ),
        (
            Vec3::new(LEAST, 0.0, 0.0),
            0,
            [min, min + 1],
            (0.5, 0.5),
            true,
        ),
        (
            Vec3::new(0.0, 0.0, LEAST),
            1,
            [min, min + 1],
            (0.5, 0.5),
            true,
        ),
    ];
    for (origin, axis, range, (x, z), holds) in cases {
        let found = met(&strip(origin, axis, range, seeds), x, z)?;
        ensure!(
            found == [holds; 3],
            "the cells {range:?} on axis {axis} from {origin:?}: an overlap, a ray and a sweep \
             at ({x}, {z}) met {found:?}, where the field {} there",
            if holds { "lies" } else { "holds no cell" }
        );
    }
    Ok(())
}

#[test]
fn an_empty_range_of_cells_at_either_end_meets_nothing() {
    empty_ends(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_span_narrowed_before_it_is_seen_empty_is_refused() {
    refused(empty_ends(&[Seed::SpanNarrowed]), "holds no cell");
}

/// A heightfield shown what another kept reports itself whole, as at its
/// first sight, and none after; shown what it kept itself, nothing. Another
/// grid is another field, and so is another version on the same grid, whose
/// heights may differ at one sample, the last.
fn grids(seeds: &[Seed]) -> Check {
    let flat: fn([i32; 2]) -> f32 = |_| 0.0;
    let raised: fn([i32; 2]) -> f32 = |_| 10.0;
    let corner: fn([i32; 2]) -> f32 = |c| f32::from(u8::from(c == [4, 4]));
    let at = |x: f32, max, height, version| {
        let origin = Vec3::new(x, 0.0, 0.0);
        let field = Heightfield::new(Entity::default(), 1, origin, 1.0, [0, 0], max, height);
        field.versioned(version).seeded(seeds)
    };
    let (a, b, c) = (
        at(0.0, [4, 4], flat, 0),
        at(100.0, [4, 4], flat, 0),
        at(0.0, [4, 5], flat, 0),
    );
    let (d, e) = (at(0.0, [4, 4], raised, 1), at(0.0, [4, 4], corner, 2));
    let mut seen = None;
    let mut boxes = 0;
    let mut first = |f: &Heightfield<_>| f.changes(&mut seen, &mut |_, _, _| boxes += 1);
    let sights = [&a, &a, &b, &b, &c, &a, &d, &d, &e, &a].map(&mut first);
    ensure!(
        sights == [false, true, false, true, false, false, false, true, false, false] && boxes == 0,
        "shown each other's, five heightfields held what they saw {sights:?}"
    );
    Ok(())
}

#[test]
fn a_heightfield_shown_what_another_kept_reports_itself_whole() {
    grids(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_heightfield_that_keeps_nothing_of_its_grid_is_refused() {
    refused(grids(&[Seed::GridUnkept]), "held what they saw");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_heightfield_that_keeps_its_grid_and_not_its_version_is_refused() {
    refused(
        grids(&[Seed::VersionUnkept, Seed::Unaudited]),
        "held what they saw",
    );
}
