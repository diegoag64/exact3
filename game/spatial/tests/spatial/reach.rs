//! Never more work than what is there (LLP 1177.010 W10): a request generates no
//! more keys than the smaller of its own volume in cells and the cells the grid
//! holds, and reaches no more than twice that many cells; with two entities at
//! opposite corners of the grid, with a point past its edge, and after the
//! entities that stretched the grid's bounds have gone. Each bound is stated here
//! from the shape of the world and the request, before the run.

use super::work::{place, Lattice, Lattices};
use super::*;
use exact_game_spatial::Work;
use std::time::Instant;

/// A lattice of `entities` in one layer of cells, one to a cell, and two points
/// at opposite corners `corner` cells from the origin: the grid holds
/// `entities + 2` cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Cornered {
    pub entities: u32,
    pub corner: f32,
}

pub struct Corners;

impl Game for Corners {
    type Args = Cornered;
    fn registration() -> Registration {
        meter::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, args: &Cornered) {
        let width = width(args.entities);
        Lattices::setup(
            w,
            &Lattice {
                entities: args.entities,
                width,
            },
        );
        for sign in [1.0, -1.0] {
            let at = Vec3::splat(sign * (args.corner + 0.5) * CELL);
            let pose = Pose {
                translation: at,
                ..Pose::IDENTITY
            };
            w.spawn((Transform(pose), Extent { half: Vec3::ZERO }));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Cornered) {}
}

pub fn width(n: u32) -> u32 {
    (n as f64).sqrt() as u32 * 8 / 5
}

/// The work of one request, after a refresh that is not counted.
fn counted(w: &mut World, ask: impl FnOnce(&spatial::View)) -> Work {
    spatial::of(w);
    meter::reset_work(w);
    let started = Instant::now();
    ask(&spatial::of(w));
    let work = meter::work(w);
    eprintln!("  {work:?} in {:?}", started.elapsed());
    work
}

/// The cells from the one `lo` is in to the one `hi` is in, on one axis, and one
/// more on each side for the slack a range is widened by.
fn span(lo: f32, hi: f32) -> u64 {
    ((hi / CELL).floor() - (lo / CELL).floor()) as u64 + 3
}

/// Whether a request's work is within the law: keys at most the smaller of its
/// volume and the grid's cells, and cells reached at most twice that.
fn lawful(what: &str, work: Work, volume: u64, held: u64) -> Check {
    let bound = volume.min(held);
    ensure!(
        work.keys <= bound && work.cells <= 2 * bound && work.rows == 0,
        "{what} did {work:?}, past {bound} keys and {} cells ({volume} cells of its own, {held} held)",
        2 * bound
    );
    Ok(())
}

/// Every kind of request about the corners and the lattice, at `n` entities.
fn law(n: u32, corner: f32, seeds: &[Seed]) -> Check {
    let args = Cornered {
        entities: n,
        corner,
    };
    let mut sim = Sim::new::<Corners>(args, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    let held = n as u64 + 2;
    let all = u64::MAX;
    let past = (corner + 62_145.0) * CELL;
    let centre = place(n / 2, width(n), 0);
    sim.edit(|w| -> Check {
        let mut ask = |what: String, volume: u64, request: &dyn Fn(&spatial::View)| -> Check {
            eprintln!("{what}, at {n} entities and corners {corner} cells out:");
            lawful(&what, counted(w, request), volume, held)
        };
        ask("nearest past the edge, within 0".into(), 27, &|v| {
            drop(v.nearest(Vec3::new(0.0, 0.0, past), Some(0.0), 1, Filter::ALL))
        })?;
        ask(
            "nearest past the edge, within any distance".into(),
            all,
            &|v| drop(v.nearest(Vec3::new(0.0, 0.0, past), None, 1, Filter::ALL)),
        )?;
        ask("nearest of a point far along x".into(), all, &|v| {
            drop(v.nearest(Vec3::new(1e9, 0.0, 0.0), None, 1, Filter::ALL))
        })?;
        let r = 60.0 * CELL;
        ask(
            format!("within {r} of the origin"),
            span(-r, r).saturating_pow(3),
            &|v| drop(v.within(Vec3::ZERO, r, Filter::ALL)),
        )?;
        let r = 1e5;
        ask(
            format!("within {r} of the origin"),
            span(-r, r).saturating_pow(3),
            &|v| drop(v.within(Vec3::ZERO, r, Filter::ALL)),
        )?;
        ask(
            "a box about everything".into(),
            span(-3e6, 3e6).saturating_pow(3),
            &|v| drop(v.in_box(Vec3::splat(-3e6), Vec3::splat(3e6), Filter::ALL)),
        )?;
        ask("a ray from corner to corner".into(), all, &|v| {
            drop(v.ray(Vec3::ZERO, Vec3::ONE, None, Filter::ALL))
        })?;
        ask(
            "the first a ray from corner to corner hits".into(),
            all,
            &|v| {
                let _ = v.ray_first(Vec3::splat(-1.0), -Vec3::ONE, None, Filter::ALL);
            },
        )?;
        ask(
            "within two cells in the lattice".into(),
            span(-2.0 * CELL, 2.0 * CELL).saturating_pow(3),
            &|v| drop(v.within(centre, 2.0 * CELL, Filter::ALL)),
        )?;
        ask(
            "a ray of ten cells in the lattice".into(),
            (10 + 2) * 8,
            &|v| drop(v.ray(centre, Vec3::X, Some(10.0 * CELL), Filter::ALL)),
        )?;
        ask(
            "nearest within four cells in the lattice".into(),
            (2 * (4 + 2) + 1u64).pow(3),
            &|v| drop(v.nearest(centre, Some(4.0 * CELL), 3, Filter::ALL)),
        )?;
        proven(w, "after the requests")
    })
}

#[test]
fn a_request_reaches_no_more_than_it_asks_and_the_grid_holds() {
    for n in [1_000, 64_000] {
        law(n, 200_000.0, &[]).unwrap();
        law(n, 30.0, &[]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_keys_generated_past_the_cells_held_are_refused() {
    refused(law(1_000, 30.0, &[Seed::Unbudgeted]), " held)");
    refused(law(64_000, 30.0, &[Seed::Unbudgeted]), " held)");
}

/// A lattice, and one entity sent to a corner of the grid and back: after it is
/// back, a ray that climbs out of the lattice's layer and a nearest query above
/// it do the work of the lattice alone.
///
/// The ray walks at most three stretches before it leaves the cells about the
/// layer, each of at most 2 by 2 by 2 cells: 24. The nearest query, ten cells
/// above the lattice, reads ring ten and ring eleven within the layer, at most
/// 23 by 23 cells, and stops: the nearest box's farthest point is less than ten
/// and a half cells away, and every box past ring eleven at least ten and a
/// little less than one.
fn bounds_shrink(n: u32, seeds: &[Seed]) -> Check {
    let width = width(n);
    let mut sim = Sim::new::<Lattices>(Lattice { entities: n, width }, 1, Identity::default())
        .map_err(text)?;
    inject(&mut sim, seeds);
    let centre = place(n / 2, width, 0);
    sim.edit(|w| -> Check {
        let e = w
            .query::<&Extent>()
            .iter()
            .map(|r| r.0)
            .next()
            .expect("an entity");
        let home = w.require::<Transform>(e).0.translation;
        w.require_mut::<Transform>(e).0.translation = Vec3::splat(250_000.0 * CELL);
        w.propagate();
        spatial::of(w);
        w.require_mut::<Transform>(e).0.translation = home;
        w.propagate();
        eprintln!("{n} entities, a ray up out of the lattice:");
        let ray = counted(w, |v| {
            drop(v.ray(centre, Vec3::new(0.3, 0.2, 1.0), None, Filter::ALL))
        });
        ensure!(
            ray.keys <= 24 && ray.cells <= 24,
            "a ray out of the lattice at {n} entities did {ray:?}, past 24 keys and cells"
        );
        eprintln!("{n} entities, nearest above the lattice:");
        let above = centre + Vec3::new(0.0, 0.0, 10.0 * CELL);
        let near = counted(w, |v| drop(v.nearest(above, None, 1, Filter::ALL)));
        ensure!(
            near.keys <= 23 * 23 && near.cells <= 23 * 23,
            "nearest above the lattice at {n} entities did {near:?}, past {} keys and cells",
            23 * 23
        );
        proven(w, "after the entity came back")
    })
}

#[test]
fn bounds_shrink_when_what_stretched_them_goes() {
    bounds_shrink(1_000, &[]).unwrap();
    bounds_shrink(64_000, &[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_bounds_that_only_grow_are_refused() {
    refused(
        bounds_shrink(1_000, &[Seed::BoundsGrow]),
        "a ray out of the lattice at 1000",
    );
    refused(
        bounds_shrink(64_000, &[Seed::BoundsGrow]),
        "a ray out of the lattice at 64000",
    );
}
