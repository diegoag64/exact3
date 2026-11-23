//! Room for physics: the candidates of each kind of request are the entities
//! whose boxes it touches, in entity order, with no test of a shape within them;
//! a caller reads the world while it goes through them, and tests its own shapes.

use super::*;
use exact_game_spatial::{InBox, Nearest, RayRequest, Within};

/// Candidates of every kind, in random worlds, against brute scans of the
/// world's boxes.
fn candidates(seeds: &[Seed]) -> Check {
    for world in 0..6u64 {
        let args = Scatter {
            seed: world + 900,
            entities: 250,
            flat: world % 3 == 2,
        };
        let mut sim = Sim::new::<Scattered>(args, world, Identity::default()).map_err(text)?;
        inject(&mut sim, seeds);
        let mut rng = Rng(world * 13 + 5);
        sim.edit(|w| -> Check {
            let all = boxes(w);
            for q in 0..60 {
                let f = filter(w, &mut rng);
                let at = format!("in world {world}, request {q}");
                let c = rng.point(30.0, false);
                let r = rng.range(0.0, 9.0);
                let view = spatial::of(w);
                let found = view.candidates(&Within { center: c, radius: r, filter: f.filter });
                ensure!(found == brute_within(&all, c, r, &f), "the candidates within {r} of {c:?} {at}");
                let q_box = Aabb { min: c, max: c + Vec3::splat(r) };
                let found = view.candidates(&InBox { min: q_box.min, max: q_box.max, filter: f.filter });
                ensure!(found == brute_in_box(&all, q_box, &f), "the candidates in {q_box:?} {at}");
                let (k, max) = (rng.below(7) as usize, rng.chance(50).then(|| if rng.chance(20) { 0.0 } else { rng.range(0.0, 20.0) }));
                let found = view.candidates(&Nearest { point: c, max, k, filter: f.filter });
                let brute = brute_nearest_candidates(&all, c, max, k, &f);
                ensure!(
                    found == brute,
                    "the candidates of the {k} nearest {c:?} within {max:?} {at} are {found:?}, and a scan's {brute:?}"
                );
                let d = Vec3::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0));
                let d = if d == Vec3::ZERO { Vec3::X } else { d };
                let max = rng.chance(50).then(|| rng.range(0.0, 40.0));
                let found = view.candidates(&RayRequest { origin: c, direction: d, max, filter: f.filter });
                let mut brute: Vec<Entity> = brute_ray(&all, c, d, max, &f).iter().map(|h| h.entity).collect();
                brute.sort_unstable();
                ensure!(found == brute, "the candidates of a ray from {c:?} along {d:?} {at}");
            }
            proven(w, "after the candidates")
        })?;
    }
    Ok(())
}

#[test]
fn candidates_are_the_boxes_a_request_touches() {
    candidates(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_nearest_candidates_bounded_by_the_nearest_points_are_refused() {
    refused(candidates(&[Seed::NearByNear]), "the candidates of the");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_candidates_that_ignore_the_filter_are_refused() {
    refused(candidates(&[Seed::FilterIgnored]), "the candidates");
}

/// A shape of a caller's own in every box: a ball at the centre of each box, as
/// wide as its least half extent, or the point at its centre where a matrix
/// places it; read from the world while the candidates are walked. The nearest
/// shapes found from the nearest candidates are the nearest of a scan of every
/// shape.
#[test]
fn a_caller_tests_its_own_shapes_while_reading_the_world() {
    let args = Scatter {
        seed: 77,
        entities: 300,
        flat: false,
    };
    let mut sim = Sim::new::<Scattered>(args, 3, Identity::default()).unwrap();
    let mut rng = Rng(19);
    sim.edit(|w| {
        let ball = |w: spatial::Reader, e: Entity| -> Option<(Vec3, f32)> {
            let pose = w.get::<WorldPose>(e)?.0;
            let half = w.get::<Extent>(e)?.half;
            if let Some(m) = w.get::<WorldMatrix>(e) {
                return Some((Vec3::new(m.0[3][0], m.0[3][1], m.0[3][2]), 0.0));
            }
            let s = Vec3::new(pose.scale.x.abs(), pose.scale.y.abs(), pose.scale.z.abs());
            let least = (half.x * s.x).min(half.y * s.y).min(half.z * s.z);
            Some((pose.translation, least))
        };
        let gap = |(at, r): (Vec3, f32), p: Vec3| ((at - p).length() - r).max(0.0);
        let every: Vec<Entity> = boxes(w)
            .iter()
            .filter(|b| passes(b.0, b.2, &Made::ALL))
            .map(|b| b.0)
            .collect();
        for _ in 0..200 {
            let p = rng.point(30.0, false);
            let k = 1 + rng.below(4) as usize;
            let view = spatial::of(w);
            let mut mine: Vec<(f32, Entity)> = view
                .candidates(&Nearest {
                    point: p,
                    max: None,
                    k,
                    filter: Filter::ALL,
                })
                .into_iter()
                .filter_map(|e| Some((gap(ball(view.reader(), e)?, p), e)))
                .collect();
            let mut scan: Vec<(f32, Entity)> = every
                .iter()
                .filter_map(|e| Some((gap(ball(view.reader(), *e)?, p), *e)))
                .collect();
            for list in [&mut mine, &mut scan] {
                list.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.index.cmp(&b.1.index)));
                list.truncate(k);
            }
            assert_eq!(mine, scan, "the {k} nearest balls to {p:?}");
        }
    });
}
