use super::extremes::{bare, put, Tiny};
use super::*;
use spatial::Nearest;
struct One;
impl Grid for One {
    const CELL: f32 = 1.0;
    const COARSE: u32 = 8;
}
fn edges<G: Grid>(seeds: &[Seed], zero_k: bool) -> Check {
    let mut sim = bare::<G>(seeds);
    sim.edit(|w| {
        for full in [false, true] {
            if full {
                put(w, Vec3::splat(G::CELL * 0.5), Vec3::splat(G::CELL * 0.25));
            }
            let all = boxes(w);
            for p in [Vec3::splat(G::CELL * 0.5), Vec3::splat(G::CELL * 0.75)] {
                let q = Nearest {
                    point: p,
                    max: Some(0.0),
                    k: if zero_k { 0 } else { 1 },
                    filter: Filter::ALL,
                };
                let expected = brute_nearest(&all, p, q.max, q.k, &Made::ALL);
                let candidates = brute_nearest_candidates(&all, p, q.max, q.k, &Made::ALL);
                let v = spatial::of(w);
                ensure!(
                    v.nearest(p, q.max, q.k, q.filter) == expected,
                    "nearest edge differs from scan"
                );
                ensure!(
                    v.candidates(&q) == candidates,
                    "candidate edge differs from scan"
                );
                let mut out = [Vec::new(), Vec::new()];
                v.nearest_each(&[q, q], &mut out);
                ensure!(
                    out == [expected.clone(), expected],
                    "batch edge differs from scan"
                );
                let mut out = [Vec::new(), Vec::new()];
                v.candidates_each(&[q, q], &mut out);
                ensure!(
                    out == [candidates.clone(), candidates],
                    "candidate batch edge differs from scan"
                );
            }
        }
        Ok(())
    })
}
#[test]
fn nearest_zero_maximum_includes_surface_and_interior() {
    edges::<One>(&[], false).unwrap();
    edges::<Tiny>(&[], false).unwrap();
}
#[test]
fn nearest_zero_k_in_empty_and_full_worlds() {
    edges::<One>(&[], true).unwrap();
    edges::<Tiny>(&[], true).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_closed_bound_is_refused() {
    refused(edges::<One>(&[Seed::ClosedBound], false), "nearest edge");
}
#[cfg(debug_assertions)]
#[test]
fn seeded_empty_bound_is_refused() {
    assert!(panics(|| {
        let _ = edges::<One>(&[Seed::EmptyBound], true);
    })
    .unwrap()
    .contains("k of them"));
}
