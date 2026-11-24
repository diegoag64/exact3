//! Check 2 (LLP 1177.010 W10): a refresh reads the rows that changed, and a query
//! the cells its request reaches, at sizes 64 times apart. Each bound is stated
//! here, before the run, from the shape of the world and the request.

use super::*;

/// Entities on a plane through the middle of a layer of cells, one in each cell of
/// a grid `width` cells wide, each a box
/// of half a quarter of a unit away from its cell's faces: every box is in one
/// cell, and the coarse list is empty.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Lattice {
    pub entities: u32,
    pub width: u32,
}

pub struct Lattices;

impl Game for Lattices {
    type Args = Lattice;
    fn registration() -> Registration {
        meter::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, args: &Lattice) {
        for i in 0..args.entities {
            let at = place(i, args.width, 0);
            w.spawn((
                Transform(Pose {
                    translation: at,
                    ..Pose::IDENTITY
                }),
                Extent {
                    half: Vec3::splat(0.25),
                },
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Lattice) {}
}

/// Where entity `i` of the lattice is after it moved `moved` times: three cells
/// along x a move, and a quarter of a cell along y within its cell.
pub fn place(i: u32, width: u32, moved: u32) -> Vec3 {
    let (x, y) = ((i % width) as f32, (i / width) as f32);
    let wiggle = 0.6 + 0.3 * (i % 3) as f32;
    Vec3::new(
        (x + 3.0 * moved as f32) * CELL + wiggle,
        y * CELL + wiggle,
        1.0,
    )
}

/// `k` entities of `n`, spread across the lattice.
pub fn movers(n: u32, k: u32) -> Vec<u32> {
    (0..k).map(|j| (j * (n / k) + 7) % n).collect()
}

pub fn shift(w: &mut World, movers: &[u32], width: u32, moved: u32) {
    for &i in movers {
        let e = w
            .query::<&Extent>()
            .iter()
            .map(|r| r.0)
            .find(|e| e.index == i)
            .unwrap();
        w.require_mut::<Transform>(e).0.translation = place(i, width, moved);
    }
    w.propagate();
}

/// The work of one call after a refresh: the refresh is run first, uncounted.
fn counted<T>(w: &mut World, ask: impl FnOnce(&mut World) -> T) -> spatial::Work {
    spatial::of(w);
    meter::reset_work(w);
    ask(w);
    meter::work(w)
}

pub const K: u32 = 10;

/// The bounds, stated before the run:
/// - a refresh after `K` entities moved reads `K` rows, moves `K` entries, and
///   makes two cell edits for each (out of one cell, into another), each
///   comparing the index with at most 33 nodes of a cell's set and moving no
///   other; no rebuild;
/// - a refresh after nothing moved does nothing;
/// - `within` a radius of two cells looks up at most 6 by 6 cells (the ball's
///   reach and a margin, on the one layer of cells that holds boxes) and tests at
///   most one entry in each; `in_box` over 4 by 4 cells at most 5 by 5; a ray of 10
///   cells at most 9 new cells in each of its 11 stretches; `nearest` of 4 at most
///   the rings out to 4 cells, 9 by 9. Each generates no more keys than the cells
///   it looks up.
fn law(n: u32, seeds: &[Seed]) -> Check {
    let width = (n as f64).sqrt() as u32 * 8 / 5;
    let mut sim = Sim::new::<Lattices>(Lattice { entities: n, width }, 1, Identity::default())
        .map_err(text)?;
    inject(&mut sim, seeds);
    let k = K as u64;
    sim.edit(|w| {
        spatial::of(w);
    });

    let idle = sim.edit(|w| {
        meter::reset_work(w);
        spatial::of(w);
        meter::work(w)
    });
    // The crowded reading is of the cells as they are, not work.
    let none = spatial::Work {
        crowded: idle.crowded,
        crowded_cell: idle.crowded_cell,
        ..spatial::Work::default()
    };
    ensure!(
        idle == none,
        "a refresh with nothing moved at {n} entities did {idle:?}"
    );

    let moving = movers(n, K);
    sim.edit(|w| shift(w, &moving, width, 1));
    let refresh = sim.edit(|w| {
        meter::reset_work(w);
        spatial::of(w);
        meter::work(w)
    });
    eprintln!("{n} entities, {K} moved: the refresh {refresh:?}");
    ensure!(
        refresh.rows <= k
            && refresh.moved <= k
            && refresh.cell_edits <= 2 * k
            && refresh.compared <= 2 * k * 33
            && refresh.shifted == 0
            && refresh.rebuilds == 0,
        "a refresh after {K} of {n} moved did {refresh:?}, past {k} rows, {k} moves, {} cell edits \
         and {} comparisons",
        2 * k,
        2 * k * 33
    );

    let centre = place(n / 2, width, 0);
    let within = sim.edit(|w| {
        counted(w, |w| {
            spatial::of(w).within(centre, 2.0 * CELL, Filter::ALL)
        })
    });
    let in_box = sim.edit(|w| {
        counted(w, |w| {
            spatial::of(w).in_box(centre, centre + Vec3::splat(4.0 * CELL - 0.5), Filter::ALL)
        })
    });
    let ray = sim.edit(|w| {
        counted(w, |w| {
            spatial::of(w).ray(
                centre,
                Vec3::new(1.0, 0.3, 0.0),
                Some(10.0 * CELL),
                Filter::ALL,
            )
        })
    });
    let nearest =
        sim.edit(|w| counted(w, |w| spatial::of(w).nearest(centre, None, 4, Filter::ALL)));
    eprintln!(
        "{n} entities: within {within:?}, in_box {in_box:?}, ray {ray:?}, nearest {nearest:?}"
    );
    for (what, work, cells) in [
        ("within", within, 36),
        ("in_box", in_box, 25),
        ("ray", ray, 99),
        ("nearest", nearest, 81),
    ] {
        ensure!(
            work.keys <= cells && work.cells <= cells && work.entries <= cells && work.rows == 0,
            "{what} at {n} entities did {work:?}, past {cells} keys, cells and entries"
        );
    }
    Ok(())
}

#[test]
fn a_refresh_reads_what_moved_and_a_query_what_it_reaches() {
    law(1_000, &[]).unwrap();
    law(64_000, &[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_refresh_that_rebuilds_is_refused() {
    refused(
        law(1_000, &[Seed::RebuildEveryRefresh]),
        "with nothing moved at 1000 entities",
    );
    refused(
        law(64_000, &[Seed::RebuildEveryRefresh]),
        "with nothing moved at 64000 entities",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_query_that_scans_every_entity_is_refused() {
    refused(
        law(1_000, &[Seed::QueryScansAll]),
        "within at 1000 entities",
    );
    refused(
        law(64_000, &[Seed::QueryScansAll]),
        "within at 64000 entities",
    );
}

#[cfg(debug_assertions)]
#[test]
fn a_game_reads_a_snapshot_without_the_engine_key() {
    for n in [1_000, 8_000] {
        let width = (n as f64).sqrt() as u32 * 8 / 5;
        let mut sim =
            Sim::new::<Lattices>(Lattice { entities: n, width }, 1, Identity::default()).unwrap();
        sim.edit(|world| {
            let centre = place(n / 2, width, 0);
            let view = spatial::of(world);
            let before = view.work();
            let _ = view.within(centre, 2.0 * CELL, Filter::ALL);
            let after = view.work();
            assert!(after.cells > before.cells, "{n}: {before:?} -> {after:?}");
            assert!(
                after.entries >= before.entries,
                "{n}: {before:?} -> {after:?}"
            );
        });
    }
}
