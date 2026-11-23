//! A cell is one load where the dense table covers it: a request in the
//! uniform lattice, one entity a cell, probes the open-addressed table for no
//! cell, alone or in a batch, at 1,000 and 64,000 entities; bounds that grow
//! past the dense table and shrink back change no answer; and whether a table
//! is laid is a function of the world alone.

use super::reach::width;
use super::work::{place, Lattice, Lattices};
use super::*;
use spatial::{Aabb, InBox, Nearest, RayRequest, Within};

/// The probes and cells of each kind of request about the lattice's middle,
/// alone and in a batch of 40. The bound, stated before the run: no probe, and
/// at least one cell.
fn probes(n: u32, seeds: &[Seed]) -> Check {
    let width = width(n);
    let lattice = Lattice { entities: n, width };
    let mut sim = Sim::new::<Lattices>(lattice, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| {
        spatial::of(w);
        let middle = place(n / 2 + width / 2, width, 0);
        let at = |i: u32| middle + Vec3::new((i % 7) as f32 * 0.7, (i / 7) as f32 * 0.9, 0.0);
        let within: Vec<_> = (0..40)
            .map(|i| Within {
                center: at(i),
                radius: 5.0,
                filter: Filter::ALL,
            })
            .collect();
        let boxes: Vec<_> = (0..40)
            .map(|i| InBox {
                min: at(i) - Vec3::splat(3.0),
                max: at(i) + Vec3::splat(3.0),
                filter: Filter::layers(1),
            })
            .collect();
        let nearest: Vec<_> = (0..40)
            .map(|i| Nearest {
                point: at(i),
                max: Some(9.0),
                k: 8,
                filter: Filter::ALL,
            })
            .collect();
        let rays: Vec<_> = (0..40)
            .map(|i| RayRequest {
                origin: at(i),
                direction: Vec3::new(1.0, 0.4, 0.0),
                max: Some(20.0),
                filter: Filter::ALL,
            })
            .collect();
        let (mut found, mut near, mut hits) =
            (vec![vec![]; 40], vec![vec![]; 40], vec![vec![]; 40]);
        let mut first = vec![None; 40];
        let (direction, b) = (rays[0].direction, boxes[0]);
        let asks = ["within", "in_box", "nearest", "ray", "ray_first"];
        let each = [
            "within_each",
            "in_box_each",
            "nearest_each",
            "ray_each",
            "ray_first_each",
        ];
        for what in asks.into_iter().chain(each) {
            spatial::of(w);
            meter::reset_work(w);
            let view = spatial::of(w);
            match what {
                "within" => drop(view.within(at(0), 5.0, Filter::ALL)),
                "in_box" => drop(view.in_box(b.min, b.max, b.filter)),
                "nearest" => drop(view.nearest(at(0), Some(9.0), 8, Filter::ALL)),
                "ray" => drop(view.ray(at(0), direction, Some(20.0), Filter::ALL)),
                "ray_first" => _ = view.ray_first(at(0), direction, None, Filter::ALL),
                "within_each" => view.within_each(&within, &mut found),
                "in_box_each" => view.in_box_each(&boxes, &mut found),
                "nearest_each" => view.nearest_each(&nearest, &mut near),
                "ray_each" => view.ray_each(&rays, &mut hits),
                _ => view.ray_first_each(&rays, &mut first),
            }
            let work = meter::work(w);
            eprintln!(
                "{what} at {n}: {} probes, {} cells",
                work.probes, work.cells
            );
            ensure!(
                !cfg!(debug_assertions) || work.probes == 0 && work.cells > 0,
                "{what} at {n} probed the table for {} cells of {}",
                work.probes,
                work.cells
            );
        }
        Ok(())
    })
}

#[test]
fn a_request_the_dense_table_covers_probes_no_cell() {
    for n in [1_000, 64_000] {
        probes(n, &[]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_probe_a_cell_is_refused() {
    for n in [1_000, 64_000] {
        refused(probes(n, &[Seed::ProbeEveryCell]), "probed the table");
    }
}

/// A lattice whose corner entity walks out past the dense table, eight cells a
/// step, until the cells held no longer call for one, and back until they do.
/// One entity is taken away while the table is laid and put back while it is
/// not, another the other way round, so a cell is emptied and its key held
/// again across each change. After each step the kept index is the one
/// rebuilt, and every kind of request, alone and in a batch, answers as the
/// scan does. Says, in a development build, the modes seen in turn: `D`
/// where a request at the lattice's middle probes for no cell, `S` where it
/// does.
fn bounds(seeds: &[Seed]) -> Result<String, String> {
    let lattice = Lattice {
        entities: 400,
        width: 20,
    };
    let mut sim = Sim::new::<Lattices>(lattice, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    let steps = (0..48).chain((0..48).rev());
    sim.edit(|w| {
        let held: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
        let (corner, early, late) = (held[0], held[210], held[147]);
        let (half, mut modes) = (Vec3::splat(0.25), String::new());
        for (step, out) in steps.enumerate() {
            let at = Vec3::new(-16.0 * out as f32, 0.7, 1.0);
            w.require_mut::<Transform>(corner).0.translation = at;
            match step {
                10 => drop(w.remove::<Extent>(early)),
                40 => drop(w.remove::<Extent>(late)),
                44 => w.insert(early, Extent { half }),
                80 => w.insert(late, Extent { half }),
                _ => {}
            }
            w.propagate();
            proven(w, &format!("at step {step}"))?;
            spatial::of(w);
            meter::reset_work(w);
            drop(spatial::of(w).within(Vec3::new(20.0, 20.0, 1.0), 1.0, Filter::ALL));
            let mode = if meter::work(w).probes == 0 { 'D' } else { 'S' };
            if !modes.ends_with(mode) {
                modes.push(mode);
            }
            scanned(w, at).map_err(|why| format!("step {step}: {why}"))?;
        }
        Ok(modes)
    })
}

/// Every kind of request about a point, alone and in a batch, against the scan.
fn scanned(w: &mut World, at: Vec3) -> Check {
    let all = boxes(w);
    let view = spatial::of(w);
    let points = [at, Vec3::new(3.0, 3.0, 1.0), Vec3::new(-40.0, 5.0, 1.0)];
    let mut within = vec![];
    let (mut boxed, mut near, mut rays) = (vec![], vec![], vec![]);
    for (i, p) in points.into_iter().enumerate() {
        let direction = [Vec3::new(1.0, 0.3, 0.0), Vec3::new(-1.0, 0.1, 0.0)][i % 2];
        let b = Aabb {
            min: p - Vec3::splat(6.0),
            max: p + Vec3::splat(6.0),
        };
        let found = view.within(p, 7.0, Filter::ALL);
        let want = brute_within(&all, p, 7.0, &Made::ALL);
        ensure!(found == want, "within found {found:?}, not {want:?}");
        let found = view.in_box(b.min, b.max, Filter::ALL);
        let want = brute_in_box(&all, b, &Made::ALL);
        ensure!(found == want, "in_box found {found:?}, not {want:?}");
        let found = view.nearest(p, None, 5, Filter::ALL);
        let want = brute_nearest(&all, p, None, 5, &Made::ALL);
        ensure!(
            same_near(&found, &want),
            "nearest found {found:?}, not {want:?}"
        );
        let found = view.ray(p, direction, None, Filter::ALL);
        let want = brute_ray(&all, p, direction, None, &Made::ALL);
        ensure!(
            same_hits(&found, &want),
            "ray found {found:?}, not {want:?}"
        );
        let first = view.ray_first(p, direction, None, Filter::ALL);
        ensure!(
            same_hits(first.as_slice(), &want[..want.len().min(1)]),
            "ray_first found {first:?}, not {:?}",
            want.first()
        );
        within.push(Within {
            center: p,
            radius: 7.0,
            filter: Filter::ALL,
        });
        boxed.push(InBox {
            min: b.min,
            max: b.max,
            filter: Filter::ALL,
        });
        near.push(Nearest {
            point: p,
            max: None,
            k: 5,
            filter: Filter::ALL,
        });
        rays.push(RayRequest {
            origin: p,
            direction,
            max: None,
            filter: Filter::ALL,
        });
    }
    let (mut found, mut nears) = (vec![vec![]; 3], vec![vec![]; 3]);
    let (mut hits, mut first) = (vec![vec![]; 3], vec![None; 3]);
    view.within_each(&within, &mut found);
    for (q, found) in within.iter().zip(&found) {
        let want = brute_within(&all, q.center, q.radius, &Made::ALL);
        ensure!(*found == want, "within_each found {found:?}, not {want:?}");
    }
    view.in_box_each(&boxed, &mut found);
    for (q, found) in boxed.iter().zip(&found) {
        let want = brute_in_box(
            &all,
            Aabb {
                min: q.min,
                max: q.max,
            },
            &Made::ALL,
        );
        ensure!(*found == want, "in_box_each found {found:?}, not {want:?}");
    }
    view.nearest_each(&near, &mut nears);
    for (q, found) in near.iter().zip(&nears) {
        let want = brute_nearest(&all, q.point, None, 5, &Made::ALL);
        ensure!(
            same_near(found, &want),
            "nearest_each found {found:?}, not {want:?}"
        );
    }
    view.ray_each(&rays, &mut hits);
    view.ray_first_each(&rays, &mut first);
    for ((q, found), first) in rays.iter().zip(&hits).zip(&first) {
        let want = brute_ray(&all, q.origin, q.direction, None, &Made::ALL);
        ensure!(
            same_hits(found, &want),
            "ray_each found {found:?}, not {want:?}"
        );
        ensure!(
            same_hits(first.as_slice(), &want[..want.len().min(1)]),
            "ray_first_each found {first:?}, not {:?}",
            want.first()
        );
    }
    Ok(())
}

#[test]
fn a_dense_table_dropped_and_laid_again_changes_no_answer() {
    let modes = bounds(&[]).unwrap();
    let want = if cfg!(debug_assertions) { "DSD" } else { "D" };
    assert_eq!(
        modes, want,
        "the table was not laid, dropped and laid again"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_stale_slots_kept_across_a_dropped_table_are_refused() {
    refused(bounds(&[Seed::Revived]).map(drop), "not the one rebuilt");
}

/// A row of 5,000 cells, each held, of which all but the two ends are taken
/// away, after the index first looked when `looked` and before otherwise. The
/// rule calls for no dense table over two cells 5,000 apart, so in neither
/// history is one kept, and each index is the one rebuilt. Says how many cells
/// a request at one end probed for (zero in a release).
fn ends(looked: bool, seeds: &[Seed]) -> Result<u64, String> {
    let row = Lattice {
        entities: 5_000,
        width: 5_000,
    };
    let mut sim = Sim::new::<Lattices>(row, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| {
        if looked {
            spatial::of(w);
        }
        let held: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
        for &e in &held[1..held.len() - 1] {
            w.remove::<Extent>(e);
        }
        proven(w, &format!("with the ends alone (looked first: {looked})"))?;
        meter::reset_work(w);
        let found = spatial::of(w).within(place(0, 5_000, 0), 1.0, Filter::ALL);
        ensure!(found == [held[0]], "the end found {found:?}");
        Ok(meter::work(w).probes)
    })
}

#[test]
fn whether_a_dense_table_is_laid_is_the_worlds_and_not_its_history() {
    let (after, alone) = (ends(true, &[]).unwrap(), ends(false, &[]).unwrap());
    assert_eq!(after, alone, "the two histories probe for different cells");
    assert!(
        !cfg!(debug_assertions) || alone > 0,
        "two cells 5,000 apart have a dense table"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_dense_table_kept_past_the_rule_is_refused() {
    refused(
        ends(true, &[Seed::Remembers]).map(drop),
        "not the one rebuilt",
    );
}
