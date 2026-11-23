//! Check 8: a batch answers each request as it is answered alone, in request
//! order, and looks a cell up once however many of its requests reach it: in one
//! round for `within`, `in_box` and `ray`, and in each ring or stretch the
//! requests reach together for `nearest` and `ray_first`.

use super::*;
use exact_game_spatial::{InBox, Nearest, RayRequest, Within};

/// Batches of each kind about points clustered in a few cells of random worlds,
/// compared with the same requests asked one by one; and the cells the batch
/// looked up against the cells the requests looked up alone.
fn batched(seeds: &[Seed]) -> Check {
    for world in 0..6u64 {
        let args = Scatter {
            seed: world + 400,
            entities: 300,
            flat: world % 2 == 0,
        };
        let mut sim = Sim::new::<Scattered>(args, world, Identity::default()).map_err(text)?;
        inject(&mut sim, seeds);
        let mut rng = Rng(world + 99);
        sim.edit(|w| -> Check {
            let hub = rng.point(10.0, args.flat);
            let mut near = || hub + Vec3::new(rng.range(-3.0, 3.0), rng.range(-3.0, 3.0), 0.0);
            let within: Vec<Within> = (0..40)
                .map(|_| Within {
                    center: near(),
                    radius: 3.0,
                    filter: Filter::ALL,
                })
                .collect();
            let boxes: Vec<InBox> = (0..40)
                .map(|_| {
                    let p = near();
                    InBox {
                        min: p,
                        max: p + Vec3::splat(2.5),
                        filter: Filter::layers(0b101),
                    }
                })
                .collect();
            let rays: Vec<RayRequest> = (0..40)
                .map(|_| RayRequest {
                    origin: near(),
                    direction: Vec3::new(1.0, 0.5, 0.0),
                    max: Some(12.0),
                    filter: Filter::ALL,
                })
                .collect();
            let nearest: Vec<Nearest> = (0..40)
                .map(|_| Nearest {
                    point: near(),
                    max: Some(9.0),
                    k: 3,
                    filter: Filter::ALL,
                })
                .collect();

            let (alone, batch) = both(
                w,
                |v| {
                    within
                        .iter()
                        .map(|q| v.within(q.center, q.radius, q.filter))
                        .collect()
                },
                |v, out| v.within_each(&within, out),
            );
            compare("within", world, alone, batch, |a, b| a == b)?;
            let (alone, batch) = both(
                w,
                |v| {
                    boxes
                        .iter()
                        .map(|q| v.in_box(q.min, q.max, q.filter))
                        .collect()
                },
                |v, out| v.in_box_each(&boxes, out),
            );
            compare("in_box", world, alone, batch, |a, b| a == b)?;
            let (alone, batch) = both(
                w,
                |v| {
                    rays.iter()
                        .map(|q| v.ray(q.origin, q.direction, q.max, q.filter))
                        .collect()
                },
                |v, out| v.ray_each(&rays, out),
            );
            compare("ray", world, alone, batch, |a, b| same_hits(a, b))?;
            let (alone, batch) = both(
                w,
                |v| {
                    nearest
                        .iter()
                        .map(|q| v.nearest(q.point, q.max, q.k, q.filter))
                        .collect()
                },
                |v, out| v.nearest_each(&nearest, out),
            );
            compare("nearest", world, alone, batch, |a, b| same_near(a, b))?;
            let (alone, batch) = both(
                w,
                |v| {
                    rays.iter()
                        .map(|q| v.ray_first(q.origin, q.direction, q.max, q.filter))
                        .collect()
                },
                |v, out| v.ray_first_each(&rays, out),
            );
            compare("ray_first", world, alone, batch, |a, b| {
                same_hits(a.as_slice(), b.as_slice())
            })?;
            Ok(())
        })?;
    }
    Ok(())
}

/// The results and the cells looked up, of each request asked alone and of the
/// requests asked as one batch.
#[allow(clippy::type_complexity)]
fn both<T: Default + Clone>(
    w: &mut World,
    alone: impl Fn(&spatial::View) -> Vec<T>,
    batch: impl Fn(&spatial::View, &mut [T]),
) -> ((u64, Vec<T>), (u64, Vec<T>)) {
    spatial::of(w);
    meter::reset_work(w);
    let one = alone(&spatial::of(w));
    let cells = meter::work(w).cells;
    meter::reset_work(w);
    let mut all = vec![T::default(); one.len()];
    batch(&spatial::of(w), &mut all);
    ((cells, one), (meter::work(w).cells, all))
}

fn compare<T: std::fmt::Debug>(
    what: &str,
    world: u64,
    (alone_cells, alone): (u64, Vec<T>),
    (batch_cells, batch): (u64, Vec<T>),
    same: impl Fn(&T, &T) -> bool,
) -> Check {
    let order = alone.iter().zip(&batch).position(|(a, b)| !same(a, b));
    ensure!(
        alone.len() == batch.len() && order.is_none(),
        "{what} in world {world}: a batch answered request {order:?} unlike it is answered alone"
    );
    eprintln!(
        "{what} in world {world}: {alone_cells} cells looked up alone, {batch_cells} in a batch"
    );
    ensure!(
        batch_cells < alone_cells || !cfg!(debug_assertions),
        "{what} in world {world}: a batch looked up {batch_cells} cells, and its requests alone {alone_cells}"
    );
    Ok(())
}

#[test]
fn a_batch_answers_as_its_requests_alone_and_shares_cells() {
    batched(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_batch_that_hands_a_cell_to_one_request_is_refused() {
    refused(
        batched(&[Seed::BatchFirstOwner]),
        "unlike it is answered alone",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_batch_that_looks_a_cell_up_for_each_request_is_refused() {
    refused(batched(&[Seed::BatchPerRequest]), "a batch looked up");
}
