//! Check 9, for every query: a sensor blocks nothing, and a collider on layers a
//! filter does not name is not seen.

#[cfg(debug_assertions)]
use super::refused;
use super::{entities, registration, Check};
use exact_game_collide::{self as collide, Cast, Collider, Filter, Probe, Ray, Seed, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;

/// Along the x axis: a sensor at 5, a box at 10, a box on the second layer at
/// 15, and a box at 20, each of half extent one.
pub struct Gate;

impl Game for Gate {
    type Args = ();
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, _: &()) {
        let cube = Shape::Box { half: Vec3::ONE };
        for (x, c) in [
            (5.0, Collider::sensor(cube)),
            (10.0, Collider::new(cube)),
            (15.0, Collider::new(cube).on(2)),
            (20.0, Collider::new(cube)),
        ] {
            let pose = Pose {
                translation: Vec3::new(x, 0.0, 0.0),
                ..Pose::IDENTITY
            };
            w.spawn((Transform(pose), c));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn gate(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Gate>((), 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    #[cfg(debug_assertions)]
    sim.edit(|w| seeds.iter().for_each(|s| collide::inject(w, *s)));
    #[cfg(not(debug_assertions))]
    let _ = seeds;
    sim.step(1);
    sim.edit(|w| {
        let all: Vec<Entity> = w.query::<&Collider>().iter().map(|r| r.0).collect();
        let (sensor, first, second, third) = (all[0], all[1], all[2], all[3]);
        let view = collide::of(w);
        let ray = |filter| Ray {
            origin: Vec3::ZERO,
            direction: Vec3::X,
            max: 30.0,
            filter,
        };
        let hits = |filter| -> Vec<Entity> {
            view.raycast_all(&ray(filter))
                .iter()
                .map(|h| h.entity)
                .collect()
        };
        ensure!(
            view.raycast(&ray(Filter::layers(1))).map(|h| h.entity) == Some(first),
            "a ray stopped at the sensor, or did not reach the box behind it"
        );
        ensure!(
            hits(Filter::layers(1)) == [first, third],
            "a ray on the first layer saw {:?}, not only the boxes on the first layer",
            hits(Filter::layers(1))
        );
        ensure!(
            hits(Filter::layers(2)) == [second],
            "a ray on the second layer saw {:?}",
            hits(Filter::layers(2))
        );
        ensure!(
            hits(Filter::layers(1).sensors()) == [sensor, first, third],
            "a ray that asks for sensors saw {:?}",
            hits(Filter::layers(1).sensors())
        );
        let cast = |filter| Cast {
            shape: Shape::Sphere { radius: 0.5 },
            pose: Pose::IDENTITY,
            motion: Vec3::new(30.0, 0.0, 0.0),
            filter,
        };
        ensure!(
            view.sweep(&cast(Filter::layers(1))).map(|h| h.entity) == Some(first),
            "a sweep stopped at the sensor, or did not reach the box behind it"
        );
        let swept: Vec<Entity> = view
            .sweep_all(&cast(Filter::layers(1)))
            .iter()
            .map(|h| h.entity)
            .collect();
        ensure!(
            swept == [first, third],
            "a sweep on the first layer saw {swept:?}, not only the boxes on the first layer"
        );
        let probe = |x: f32, filter| Probe {
            shape: Shape::Sphere { radius: 0.5 },
            pose: Pose {
                translation: Vec3::new(x, 0.0, 0.0),
                ..Pose::IDENTITY
            },
            filter,
        };
        ensure!(
            entities(view.overlap(&probe(5.0, Filter::layers(1)))) == [sensor],
            "an overlap does not find the sensor it is inside"
        );
        ensure!(
            entities(view.overlap(&probe(15.0, Filter::layers(1)))).is_empty(),
            "an overlap on the first layer found the box on the second"
        );
        ensure!(
            entities(view.overlap(&probe(15.0, Filter::layers(2)))) == [second],
            "an overlap on the second layer did not find its box"
        );
        ensure!(
            entities(view.overlapping(first, Filter::layers(2).except(first))).is_empty(),
            "an entity's overlap found what it does not touch"
        );
        Ok(())
    })
}

#[test]
fn a_sensor_blocks_nothing_and_other_layers_are_not_seen() {
    gate(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_sensors_that_block_are_refused() {
    refused(gate(&[Seed::SensorsBlock]), "stopped at the sensor");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_layers_ignored_are_refused() {
    refused(gate(&[Seed::LayersIgnored]), "the first layer saw");
}

/// A collider on no layer at the origin and one on the first layer at 3.
pub struct Unlayered;

impl Game for Unlayered {
    type Args = ();
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, _: &()) {
        let ball = Shape::Sphere { radius: 0.5 };
        for (x, c) in [(0.0, Collider::new(ball).on(0)), (3.0, Collider::new(ball))] {
            let pose = Pose {
                translation: Vec3::new(x, 0.0, 0.0),
                ..Pose::IDENTITY
            };
            w.spawn((Transform(pose), c));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// A collider on no layer has `Layers(0)`: the index asked directly finds it
/// for `Filter::ALL` and never by a mask, and a search for every collider
/// finds it.
fn unlayered(seeds: &[Seed]) -> Check {
    use exact_game_spatial::{self as spatial, Layers};
    let mut sim =
        Sim::new::<Unlayered>((), 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    #[cfg(debug_assertions)]
    sim.edit(|w| seeds.iter().for_each(|s| collide::inject(w, *s)));
    #[cfg(not(debug_assertions))]
    let _ = seeds;
    sim.step(1);
    sim.edit(|w| {
        let all: Vec<Entity> = w.query::<&Collider>().iter().map(|r| r.0).collect();
        collide::refresh(w);
        let row = w.get::<Layers>(all[0]).map(|l| *l);
        let index = spatial::of(w);
        let (o, r) = (Vec3::new(1.5, 0.0, 0.0), 4.0);
        let every = index.within(o, r, spatial::Filter::ALL);
        let masked = index.within(o, r, spatial::Filter::layers(u32::MAX));
        if (row, &every[..], &masked[..]) != (Some(Layers(0)), &all[..], &all[1..]) {
            return Err(format!(
                "on no layer: the row is {row:?}, the index finds {every:?} for every entity \
                 and {masked:?} by mask, not {all:?} and {:?}",
                &all[1..]
            ));
        }
        let probe = Probe {
            shape: Shape::Sphere { radius: 4.0 },
            pose: Pose {
                translation: o,
                ..Pose::IDENTITY
            },
            filter: Filter::EVERY,
        };
        let found: Vec<Entity> = collide::of(w)
            .overlap(&probe)
            .iter()
            .map(|o| o.entity)
            .collect();
        match found == all {
            true => Ok(()),
            false => Err(format!(
                "on no layer: a search for every collider found {found:?}, not {all:?}"
            )),
        }
    })
}

#[test]
fn a_collider_on_no_layer_is_found_by_every_entity_and_never_by_a_mask() {
    unlayered(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_collider_on_no_layer_given_no_row_is_refused() {
    refused(unlayered(&[Seed::NoLayersRow]), "the index finds");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_search_for_every_collider_by_mask_is_refused() {
    refused(
        unlayered(&[Seed::LayersOfNone]),
        "a search for every collider",
    );
}
