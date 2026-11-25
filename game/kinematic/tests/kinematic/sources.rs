//! A source a trigger update watches (LLP 1183.008.010 H2): a slab beneath a
//! resting sensor, made solid, changed in its layers, left out of an update
//! and shown again, each without the sensor moving, left out by an update
//! shown no source or by the update with none. Each change begins or ends
//! the pair in its update, and a rollback, a load and a fork from any tick
//! continue to the same lists, the replayed edit finding its contact again. A
//! source whose owner is gone is refused by code, and one that leaves is
//! forgotten.

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, registration, text, Check, Few};
use exact_game_collide::{self as collide, Changes, Collider, Part, Placed, Shape, Source, Touch};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{touching, Seed};
use std::any::Any;
use std::rc::Rc;

pub mod floor {
    use exact_game_core::{Data, Entity};

    /// The slab as the script left it: solid or not, its layers, and whether
    /// the update is shown it.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
    pub struct Floor {
        pub solid: bool,
        pub on: u32,
        pub shown: bool,
    }

    /// A contact as a resource holds it.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
    pub struct Heard {
        pub low: Entity,
        pub high: Entity,
        pub began: bool,
    }

    /// The contacts of the last update.
    #[derive(Clone, Debug, Default, PartialEq, Data)]
    pub struct Last {
        #[data(owned)]
        pub list: Vec<Heard>,
    }

    exact_game_core::components! { resources: [Floor, Last] }
}

use floor::{Floor, Heard, Last};

const OWNER: Entity = Entity {
    index: 0,
    generation: 0,
};
const SENSOR: Entity = Entity {
    index: 1,
    generation: 0,
};

/// A slab two wide and one high about the origin, where it is solid.
struct Slab {
    owner: Entity,
    on: u32,
    solid: bool,
}

impl Slab {
    fn of(f: &Floor) -> Slab {
        Slab {
            owner: OWNER,
            on: f.on,
            solid: f.solid,
        }
    }

    fn placed() -> Placed {
        let half = Vec3::new(1.0, 0.5, 1.0);
        Placed::new(&Shape::Box { half }, Vec3::ZERO, &Pose::IDENTITY).unwrap()
    }
}

impl Source for Slab {
    fn owner(&self) -> Entity {
        self.owner
    }
    fn on(&self) -> u32 {
        self.on
    }
    fn sweep(&self, shape: &Placed, motion: Vec3, hit: &mut dyn FnMut(Part, Touch)) {
        if let Some(t) = collide::sweep(shape, motion, &Slab::placed()).filter(|_| self.solid) {
            hit(Part::index(0), t);
        }
    }
    fn overlaps(&self, shape: &Placed) -> bool {
        self.solid && collide::overlaps(shape, &Slab::placed())
    }
}

impl Changes for Slab {
    /// What it holds of the slab is whether it was solid.
    fn changes(
        &self,
        seen: &mut Option<Rc<dyn Any>>,
        changed: &mut dyn FnMut(Part, Vec3, Vec3),
    ) -> bool {
        let Some(&was) = seen.as_ref().and_then(|s| s.downcast_ref::<bool>()) else {
            *seen = Some(Rc::new(self.solid));
            return false;
        };
        if was != self.solid {
            let half = Vec3::new(1.0, 0.5, 1.0);
            changed(Part::index(0), -half, half);
            *seen = Some(Rc::new(self.solid));
        }
        true
    }
}

/// What the script does before the update of a tick.
fn script(t: u64, f: &mut Floor) {
    match t {
        2 => f.solid = true,
        4 => f.on = 0,
        5 => f.on = 1,
        6 => f.shown = false,
        7 => f.shown = true,
        8 => f.solid = false,
        _ => {}
    }
}

/// What each update hears, by its tick: the pair begins at 2, 5 and 7, and
/// ends at 4, 6 and 8.
fn expected(t: u64) -> Vec<Heard> {
    let heard = |began| Heard {
        low: OWNER,
        high: SENSOR,
        began,
    };
    match t {
        2 | 5 | 7 => vec![heard(true)],
        4 | 6 | 8 => vec![heard(false)],
        _ => vec![],
    }
}

/// An empty slab on the first layer, and a small sensor resting in it that
/// touches that layer. Where the slab is not shown, the tick asks
/// [`touching::update`] if its argument says so, and [`touching::update_with`]
/// shown no source if not.
pub struct Slabs;
impl Game for Slabs {
    type Args = bool;
    fn registration() -> Registration {
        registration::<Few>().list(floor::list())
    }
    fn setup(w: &mut World, _: &bool) {
        w.insert_resource(Floor {
            solid: false,
            on: 1,
            shown: true,
        });
        w.insert_resource(Last::default());
        touching::begin(w);
        w.spawn(());
        let sensor = Collider::sensor(Shape::Sphere { radius: 0.2 })
            .on(0)
            .touches(1);
        w.spawn((Transform(Pose::IDENTITY), sensor));
    }
    fn tick(w: &mut World, _: &Input, unsourced: &bool) {
        let t = w.tick().0;
        script(t, &mut w.resource_mut::<Floor>());
        let floor = *w.resource::<Floor>();
        let slab = Slab::of(&floor);
        let list = match (floor.shown, unsourced) {
            (true, _) => touching::update_with(w, &[&slab]),
            (false, false) => touching::update_with(w, &[]),
            (false, true) => touching::update(w),
        };
        w.resource_mut::<Last>().list = list
            .iter()
            .map(|c| Heard {
                low: c.low,
                high: c.high,
                began: c.phase == collide::Phase::Began,
            })
            .collect();
    }
}

const TICKS: u64 = 10;

/// The last update's list after each of `ticks` steps.
fn heard(sim: &mut Sim, ticks: u64) -> Vec<Vec<Heard>> {
    (0..ticks)
        .map(|_| {
            sim.step(1);
            sim.world().resource::<Last>().list.clone()
        })
        .collect()
}

fn started(seeds: &[Seed]) -> Result<Sim, String> {
    run(seeds, false)
}

fn run(seeds: &[Seed], unsourced: bool) -> Result<Sim, String> {
    let mut sim = Sim::new::<Slabs>(unsourced, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    sim.hold_confirmation();
    Ok(sim)
}

fn slab_run(seeds: &[Seed]) -> Check {
    slab_script(seeds, false)
}

fn slab_script(seeds: &[Seed], unsourced: bool) -> Check {
    let started = |seeds: &[Seed]| run(seeds, unsourced);
    let mut sim = started(seeds)?;
    let lists = heard(&mut sim, TICKS);
    for (t, list) in lists.iter().enumerate() {
        let t = t as u64;
        ensure!(
            *list == expected(t),
            "the update at tick {t} heard {list:?}, not {:?}",
            expected(t)
        );
    }
    let budget = ForkBudget {
        ticks: 20,
        bytes: 1 << 20,
    };
    for at in 1..TICKS {
        let rest = &lists[at as usize..];
        // A rollback to the end of a tick replays the edits after it.
        let mut sim = started(seeds)?;
        let _ = heard(&mut sim, at);
        let mark = sim.checkpoint();
        let once = heard(&mut sim, TICKS - at);
        sim.restore(&mark).map_err(text)?;
        let twice = heard(&mut sim, TICKS - at);
        ensure!(
            once == rest && twice == rest,
            "after a rollback to tick {at} the lists are {twice:?}, not {rest:?}"
        );
        // So does a load of a save made there.
        let mut sim = started(seeds)?;
        let _ = heard(&mut sim, at);
        let mut loaded = Sim::load::<Slabs>(&sim.save()).map_err(text)?;
        inject(&mut loaded, seeds, &[]);
        let after = heard(&mut loaded, TICKS - at);
        ensure!(
            after == rest,
            "after a load at tick {at} the lists are {after:?}, not {rest:?}"
        );
        // And a fork made there, a new history.
        let mut fork = sim.fork(budget).map_err(text)?;
        let forked = heard(&mut fork, TICKS - at);
        ensure!(
            forked == rest,
            "after a fork at tick {at} the lists are {forked:?}, not {rest:?}"
        );
    }
    // What was held of the slab goes when it is left out, and returns with it.
    let mut sim = started(seeds)?;
    let held: Vec<usize> = (0..TICKS)
        .map(|_| {
            sim.step(1);
            sim.edit(|w| touching::observed(w))
        })
        .collect();
    ensure!(
        held == [1, 1, 1, 1, 1, 1, 0, 1, 1, 1],
        "the update held the slab at each tick {held:?}"
    );
    Ok(())
}

#[test]
fn a_source_that_changes_leaves_or_returns_begins_and_ends_its_pairs_across_a_rollback() {
    slab_run(&[]).unwrap();
}

/// The same script, the slab left out at tick 6 by an update with no source.
#[test]
fn an_update_with_no_source_ends_the_pairs_of_one_shown_before() {
    slab_script(&[], true).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_update_with_no_source_that_keeps_what_was_held_is_refused() {
    refused(
        slab_script(&[Seed::UnsourcedKeepsSeen], true),
        "the update at tick 6",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_what_was_held_of_a_source_kept_past_a_restore_is_refused() {
    refused(
        slab_run(&[Seed::ObservationKept]),
        "after a rollback to tick",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_source_that_leaves_or_changes_layers_unseen_is_refused() {
    refused(slab_run(&[Seed::SourceLeftUnseen]), "the update at tick 4");
}

/// An update and a query shown a source whose owner is gone each refuse it
/// by code.
#[test]
fn a_source_whose_owner_is_gone_is_refused() {
    let slab = Slab {
        owner: OWNER,
        on: 1,
        solid: true,
    };
    let refusal = |f: &dyn Fn(&mut World)| {
        let mut sim = started(&[]).unwrap();
        sim.step(1);
        sim.edit(|w| {
            w.despawn(OWNER);
        });
        let why = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sim.edit(f)));
        let why = why.expect_err("a source with no owner was answered");
        let text = why
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| why.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        assert!(text.starts_with("E0317"), "{text}");
    };
    refusal(&|w| drop(touching::update_with(w, &[&slab])));
    refusal(&|w| drop(collide::among(w, &[&slab])));
}
