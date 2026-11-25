//! Check 5 at its edges: what touches is one saved list, so a pair's `Ended`
//! survives both of its entities being despawned, across a load; an update is
//! computed whole and its bound checked before it writes; a fork's updates
//! report what its own world did; and two sensors can touch.

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, registration, text, Check, Few};
use exact_game_collide::{Collider, Contact, Phase, Shape};
use exact_game_core::data::{Data, Writer};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{touching, Limits, Pair, Seed, Touching};
use std::panic::{catch_unwind, AssertUnwindSafe};

fn at(x: f32) -> Transform {
    Transform(Pose {
        translation: Vec3::new(x, 0.0, 0.0),
        ..Pose::IDENTITY
    })
}

fn e(index: u32) -> Entity {
    Entity {
        index,
        generation: 0,
    }
}

fn ball() -> Collider {
    Collider::new(Shape::Sphere { radius: 0.3 })
}

fn moved(w: &mut World, who: Entity, x: f32) {
    w.require_mut::<Transform>(who).0 = at(x).0;
}

/// What an update reports, as a plain list.
fn heard(w: &mut World) -> Vec<Contact> {
    touching::update(w).iter().copied().collect()
}

fn began(a: u32, b: u32) -> Contact {
    Contact::new(e(a), e(b), Phase::Began)
}

fn ended(a: u32, b: u32) -> Contact {
    Contact::new(e(a), e(b), Phase::Ended)
}

/// The scenes, each set up by its number.
pub struct Scenes;

/// Of `Scenes`, bounded to one pair.
pub struct Single;

pub struct One;
impl Limits for One {
    const PAIRS: usize = 1;
}

fn scene(w: &mut World, n: u32) {
    touching::begin(w);
    match n {
        // A sensor and a ball inside it.
        0 => {
            w.spawn((at(0.0), Collider::sensor(Shape::Sphere { radius: 1.0 })));
            w.spawn((at(0.5), ball()));
        }
        // A sensor, a ball far off and a ball inside it.
        1 => {
            w.spawn((at(0.0), Collider::sensor(Shape::Sphere { radius: 1.0 })));
            w.spawn((at(30.0), ball()));
            w.spawn((at(0.5), ball()));
        }
        // Two sensors that touch each other's layer; one that touches the
        // other's, which touches none; a sensor touching none and a collider
        // that touches its layer; and two colliders that are not sensors.
        _ => {
            let sensor = || Collider::sensor(Shape::Sphere { radius: 1.0 });
            w.spawn((at(0.0), sensor().on(1).touches(1)));
            w.spawn((at(1.0), sensor().on(1).touches(1)));
            w.spawn((at(10.0), sensor().on(1).touches(2)));
            w.spawn((at(11.0), sensor().on(2).touches(0)));
            w.spawn((at(20.0), sensor().on(1).touches(0)));
            w.spawn((at(20.5), ball().on(4).touches(1)));
            w.spawn((at(30.0), ball()));
            w.spawn((at(30.2), ball()));
        }
    }
}

impl Game for Scenes {
    type Args = u32;
    fn registration() -> Registration {
        registration::<Few>()
    }
    fn setup(w: &mut World, n: &u32) {
        scene(w, *n);
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

impl Game for Single {
    type Args = u32;
    fn registration() -> Registration {
        registration::<One>()
    }
    fn setup(w: &mut World, n: &u32) {
        scene(w, *n);
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

fn pairs(w: &World) -> Vec<Pair> {
    w.resource::<Touching>().pairs().copied().collect()
}

fn both_despawned(seeds: &[Seed]) -> Check {
    for load in [false, true] {
        let mut sim = Sim::new::<Scenes>(0, 1, Identity::default()).map_err(text)?;
        inject(&mut sim, seeds, &[]);
        let first = sim.edit(heard);
        ensure!(first == [began(0, 1)], "the pair began as {first:?}");
        sim.edit(|w| {
            w.despawn(e(0));
            w.despawn(e(1));
        });
        if load {
            sim = Sim::load::<Scenes>(&sim.save()).map_err(text)?;
            inject(&mut sim, seeds, &[]);
        }
        let last = sim.edit(heard);
        let left = sim.edit(|w| pairs(w));
        ensure!(
            last == [ended(0, 1)] && left.is_empty(),
            "both despawned{}, the update heard {last:?} and kept {left:?}",
            if load { " and loaded" } else { "" }
        );
    }
    Ok(())
}

#[test]
fn a_pair_ends_when_both_are_despawned_across_a_load() {
    both_despawned(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_what_touched_kept_outside_saved_state_loses_the_end() {
    refused(both_despawned(&[Seed::TouchingOutsideSaved]), "and loaded");
}

/// The saved pairs are written as a list was: their number, then 16 bytes a
/// pair, in order; so a save made before they were paged holds the same bytes.
#[test]
fn the_saved_pairs_are_their_number_and_16_bytes_a_pair() {
    let mut sim = Sim::new::<Scenes>(0, 1, Identity::default()).unwrap();
    let saved = |sim: &mut Sim| {
        sim.edit(|w| {
            let mut bytes = Writer::new();
            Data::encode(&*w.resource::<Touching>(), &mut bytes);
            bytes.as_bytes().to_vec()
        })
    };
    assert_eq!(saved(&mut sim), [0, 0, 0, 0], "no pair is its number alone");
    sim.edit(heard);
    let mut list = Writer::new();
    list.len(1);
    Pair::of(e(0), e(1)).encode(&mut list);
    assert_eq!(
        saved(&mut sim),
        list.as_bytes(),
        "one pair is its number and 16 bytes"
    );
}

/// At a bound of one: the sensor's one ball leaves as the other enters (a
/// change of the list's one pair, not past the bound); then the first comes back
/// while the second stays, past the bound, which is refused before anything is
/// written.
fn bounded(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Single>(1, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    let first = sim.edit(heard);
    ensure!(first == [began(0, 2)], "the pair began as {first:?}");
    let swap = catch_unwind(AssertUnwindSafe(|| {
        sim.edit(|w| {
            moved(w, e(2), 30.0);
            moved(w, e(1), 0.5);
            heard(w)
        })
    }));
    let Ok(swap) = swap else {
        return Err("a swap of the one pair was refused as past the bound".to_string());
    };
    ensure!(
        swap == [began(0, 1), ended(0, 2)],
        "the swap heard {swap:?}"
    );
    let (refused, kept, after) = sim.edit(|w| {
        moved(w, e(2), 0.5);
        let refused = catch_unwind(AssertUnwindSafe(|| heard(w))).is_err();
        let kept = pairs(w);
        moved(w, e(2), 30.0);
        (refused, kept, heard(w))
    });
    ensure!(refused, "two pairs at a bound of one were not refused");
    ensure!(
        kept == [Pair::of(e(0), e(1))],
        "a refused update was written before its refusal: the list is {kept:?}"
    );
    ensure!(
        after.is_empty(),
        "after the refused update, the next heard {after:?}"
    );
    Ok(())
}

#[test]
fn an_update_is_computed_whole_and_its_bound_checked_before_it_writes() {
    bounded(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_update_that_writes_each_change_as_it_comes_is_refused() {
    refused(bounded(&[Seed::BoundPerChange]), "a swap of the one pair");
}

/// A pair touching, a fork, the ball moved out in the fork: each world's
/// updates report what it did.
fn forked(seeds: &[Seed]) -> Check {
    let mut parent = Sim::new::<Scenes>(0, 1, Identity::default()).map_err(text)?;
    inject(&mut parent, seeds, &[]);
    parent.hold_confirmation();
    let first = parent.edit(heard);
    ensure!(first == [began(0, 1)], "the pair began as {first:?}");
    let budget = ForkBudget {
        ticks: 20,
        bytes: 1 << 20,
    };
    let mut fork = parent.fork(budget).map_err(text)?;
    let out = fork.edit(|w| {
        moved(w, e(1), 30.0);
        heard(w)
    });
    let stayed = parent.edit(heard);
    ensure!(
        out == [ended(0, 1)] && stayed.is_empty(),
        "the ball moved out in the fork: the fork heard {out:?} and the parent {stayed:?}"
    );
    let back = fork.edit(|w| {
        moved(w, e(1), 0.5);
        heard(w)
    });
    let left = parent.edit(|w| {
        moved(w, e(1), 30.0);
        heard(w)
    });
    ensure!(
        back == [began(0, 1)] && left == [ended(0, 1)],
        "then back in the fork, and out in the parent: the fork heard {back:?} and the \
         parent {left:?}"
    );
    Ok(())
}

#[test]
fn a_fork_reports_what_its_own_world_did() {
    forked(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_fork_that_keeps_its_parents_revision_is_refused() {
    refused(forked(&[Seed::ForkKeepsRevision]), "moved out in the fork");
}

fn sensors(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Scenes>(2, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    let first = sim.edit(heard);
    let want = [began(0, 1), began(2, 3), began(4, 5)];
    ensure!(
        first == want,
        "two sensors, and a sensor with a collider that touches its layer, heard {first:?}, \
         not {want:?}"
    );
    let again = sim.edit(heard);
    ensure!(again.is_empty(), "the next update heard {again:?}");
    Ok(())
}

#[test]
fn two_sensors_touch_once_and_either_ones_layers_pair_them() {
    sensors(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_sensors_that_never_pair_are_refused() {
    refused(sensors(&[Seed::SensorPairsIgnored]), "two sensors");
}
