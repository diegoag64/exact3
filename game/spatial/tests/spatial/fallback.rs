#![cfg(debug_assertions)]
use super::reach::{Cornered, Corners};
use super::*;
use spatial::{InBox, Nearest, RayRequest, Within};
fn shared(n: u32, batch: usize, seeds: &[Seed], only: Option<&str>) -> Check {
    let mut sim = Sim::new::<Corners>(
        Cornered {
            entities: n,
            corner: 200_000.0,
        },
        1,
        Identity::default(),
    )
    .map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| {
        spatial::of(w);
        let held = n as u64 + 2;
        let mut out = vec![Vec::new(); batch];
        let mut check = |name: &str, ask: &dyn Fn(&spatial::View, &mut [Vec<Entity>])| -> Check {
            if only.is_some_and(|wanted| wanted != name) {
                return Ok(());
            }
            let mut single = [Vec::new()];
            ask(&spatial::of(w), &mut single);
            meter::reset_work(w);
            ask(&spatial::of(w), &mut out);
            let work = meter::work(w);
            eprintln!("{name}: n={n}, batch={batch}, {work:?}");
            ensure!(
                work.fallback_cells <= held && work.queued_keys <= held,
                "fallback walks a request: {name} {work:?}, held={held}"
            );
            ensure!(
                out.iter().all(|x| *x == single[0]),
                "fallback answers differ"
            );
            Ok(())
        };
        // The requests cover a huge empty region beside the lattice. Their spans
        // exceed held cells, but their answers stay small even in a large batch.
        let p = Vec3::splat(300_000.0);
        check("within", &|v, o| {
            v.candidates_each(
                &vec![
                    Within {
                        center: p,
                        radius: 200_000.0,
                        filter: Filter::ALL
                    };
                    o.len()
                ],
                o,
            )
        })?;
        check("box", &|v, o| {
            v.candidates_each(
                &vec![
                    InBox {
                        min: p,
                        max: Vec3::splat(500_000.0),
                        filter: Filter::ALL
                    };
                    o.len()
                ],
                o,
            )
        })?;
        check("nearest", &|v, o| {
            v.candidates_each(
                &vec![
                    Nearest {
                        point: p,
                        max: None,
                        k: 1,
                        filter: Filter::ALL
                    };
                    o.len()
                ],
                o,
            )
        })?;
        let ray = RayRequest {
            origin: p,
            direction: Vec3::ONE,
            max: None,
            filter: Filter::ALL,
        };
        check("ray", &|v, o| v.candidates_each(&vec![ray; o.len()], o))?;
        if only.is_some_and(|wanted| wanted != "ray_first") {
            return Ok(());
        }
        let expected = spatial::of(w).ray_first(ray.origin, ray.direction, ray.max, ray.filter);
        meter::reset_work(w);
        let mut first = vec![None; batch];
        spatial::of(w).ray_first_each(&vec![ray; batch], &mut first);
        ensure!(
            meter::work(w).fallback_cells <= held,
            "fallback walks a request: ray_first"
        );
        ensure!(
            first.iter().all(|f| *f == expected),
            "first ray batch differs"
        );
        eprintln!("ray_first: n={n}, batch={batch}, {:?}", meter::work(w));
        Ok(())
    })
}
#[test]
fn oversize_batches_share_one_held_cell_walk() {
    for n in [1_000, 64_000] {
        for batch in [40, 1_000] {
            shared(n, batch, &[], None).unwrap();
        }
    }
}

#[test]
fn seeded_fallback_walk_per_request_is_refused() {
    for kind in ["within", "box", "nearest", "ray", "ray_first"] {
        refused(
            shared(1_000, 40, &[Seed::FallbackPerRequest], Some(kind)),
            "fallback walks a request",
        );
    }
}
