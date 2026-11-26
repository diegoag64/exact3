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
use super::{inject, registration, reset_work, text, work, Check, Few};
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
        hear(w, &list);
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

/// Keeps what an update heard as the last list.
fn hear(w: &mut World, list: &collide::Contacts) {
    w.resource_mut::<Last>().list = list
        .iter()
        .map(|c| Heard {
            low: c.low,
            high: c.high,
            began: c.phase == collide::Phase::Began,
        })
        .collect();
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

/// The owner of a third heightfield.
const OTHER: Entity = Entity {
    index: 2,
    generation: 0,
};

type Field = collide::Heightfield<fn([i32; 2]) -> f32>;

/// A flat heightfield of four by four cells on the first layer, its least
/// corner at `(x, 0, x)`.
fn flat(owner: Entity, x: f32) -> Field {
    let flat: fn([i32; 2]) -> f32 = |_| 0.0;
    let origin = Vec3::new(x, 0.0, x);
    collide::Heightfield::new(owner, 1, origin, 1.0, [0, 0], [4, 4], flat)
}

/// Which of the three heightfields the update of a tick is shown, in order:
/// `A` beneath the sensor and `B` far off, both the slab owner's, and `C`
/// beneath the sensor, another's; `None` asks [`touching::update`].
fn shown(t: u64) -> Option<&'static str> {
    Some(match t {
        0 | 2 | 7 => "AB",
        1 | 5 => "B",
        3 => "BA",
        4 | 11 => "A",
        6 => "",
        8 => return None,
        9 => "ABC",
        _ => "AB",
    })
}

/// What each update of the shared script hears: the sensor's pair with the
/// owner of `A` and `B` begins where `A` is shown again and ends where it is
/// not, by whatever source of that owner remains; its pair with `C`'s owner
/// begins and ends with `C`.
fn shared_heard(t: u64) -> Vec<Heard> {
    let (owner, other) = (Pair(OWNER, SENSOR), Pair(SENSOR, OTHER));
    match t {
        0 | 2 | 7 => vec![owner.heard(true)],
        1 | 5 | 8 => vec![owner.heard(false)],
        9 => vec![owner.heard(true), other.heard(true)],
        10 => vec![other.heard(false)],
        _ => vec![],
    }
}

struct Pair(Entity, Entity);
impl Pair {
    fn heard(&self, began: bool) -> Heard {
        Heard {
            low: self.0,
            high: self.1,
            began,
        }
    }
}

/// The slabs' sensor and owner, another owner, and the three heightfields.
pub struct Shared;
impl Game for Shared {
    type Args = ();
    fn registration() -> Registration {
        registration::<Few>().list(floor::list())
    }
    fn setup(w: &mut World, _: &()) {
        Slabs::setup(w, &false);
        w.spawn(());
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let [a, b, c] = [flat(OWNER, -2.0), flat(OWNER, 100.0), flat(OTHER, -2.0)];
        let list = match shown(w.tick().0) {
            None => touching::update(w),
            Some(names) => {
                let sources: Vec<&dyn Changes> = names
                    .chars()
                    .map(|n| match n {
                        'A' => &a as &dyn Changes,
                        'B' => &b,
                        _ => &c,
                    })
                    .collect();
                touching::update_with(w, &sources)
            }
        };
        hear(w, &list);
    }
}

const SHARED: u64 = 12;

/// What a script of updates shows each, and what each must hear.
struct Script {
    ticks: u64,
    shown: fn(u64) -> Option<&'static str>,
    heard: fn(u64) -> Vec<Heard>,
}

/// A script of `G`'s updates live, and after a rollback to, a load at and a
/// fork from the end of each tick.
fn scripted<G: Game>(args: G::Args, seeds: &[Seed], script: &Script) -> Check {
    let Script { ticks, shown, .. } = *script;
    let started = || -> Result<Sim, String> {
        let mut sim = Sim::new::<G>(args.clone(), 1, Identity::default()).map_err(text)?;
        inject(&mut sim, seeds, &[]);
        sim.hold_confirmation();
        Ok(sim)
    };
    let lists = heard(&mut started()?, ticks);
    for (t, list) in lists.iter().enumerate() {
        let want = (script.heard)(t as u64);
        ensure!(
            *list == want,
            "shown {:?}, the update at tick {t} heard {list:?}, not {want:?}",
            shown(t as u64)
        );
    }
    let budget = ForkBudget {
        ticks: 20,
        bytes: 1 << 20,
    };
    for at in 1..ticks {
        let rest = &lists[at as usize..];
        let mut sim = started()?;
        let _ = heard(&mut sim, at);
        let mark = sim.checkpoint();
        let _ = heard(&mut sim, ticks - at);
        sim.restore(&mark).map_err(text)?;
        let twice = heard(&mut sim, ticks - at);
        ensure!(
            twice == rest,
            "after a rollback to tick {at} the lists are {twice:?}, not {rest:?}"
        );
        let mut sim = started()?;
        let _ = heard(&mut sim, at);
        let mut loaded = Sim::load::<G>(&sim.save()).map_err(text)?;
        inject(&mut loaded, seeds, &[]);
        let after = heard(&mut loaded, ticks - at);
        ensure!(
            after == rest,
            "after a load at tick {at} the lists are {after:?}, not {rest:?}"
        );
        let mut fork = sim.fork(budget).map_err(text)?;
        let forked = heard(&mut fork, ticks - at);
        ensure!(
            forked == rest,
            "after a fork at tick {at} the lists are {forked:?}, not {rest:?}"
        );
    }
    Ok(())
}

fn shared(seeds: &[Seed]) -> Check {
    let script = Script {
        ticks: SHARED,
        shown,
        heard: shared_heard,
    };
    scripted::<Shared>((), seeds, &script)
}

#[test]
fn sources_that_share_an_owner_each_begin_and_end_its_pairs() {
    shared(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_one_observation_of_each_owner_is_refused() {
    refused(
        shared(&[Seed::SourcesByOwner]),
        "the update at tick 1 heard []",
    );
}

/// Which of two heightfields the update of a tick is shown, in order: `A` and
/// `B` share the slab owner and one cell beneath the sensor, `A` at height zero
/// through it at version 0 and `B` at ten above it at version 1. At 1 one
/// replaces the other, at 6 the first of two.
fn levels(t: u64) -> Option<&'static str> {
    Some(match t {
        0 | 3 | 4 | 9 | 11 => "A",
        1 | 2 | 10 => "B",
        5 | 8 => "AB",
        _ => "BB",
    })
}

/// The pair begins where `A` returns and ends where it leaves.
fn levels_heard(t: u64) -> Vec<Heard> {
    let pair = Pair(OWNER, SENSOR);
    match t {
        0 | 3 | 8 | 11 => vec![pair.heard(true)],
        1 | 6 | 10 => vec![pair.heard(false)],
        _ => vec![],
    }
}

/// The ticks whose update is shown the heightfields shown at the tick before.
const REPEATS: [u64; 3] = [2, 4, 7];

/// The slabs' sensor and owner, and the two heightfields, each made keeping
/// its grid and not its version, and unaudited, where the argument says so.
pub struct Heights;
impl Game for Heights {
    type Args = bool;
    fn registration() -> Registration {
        registration::<Few>().list(floor::list())
    }
    fn setup(w: &mut World, _: &bool) {
        Slabs::setup(w, &false);
    }
    fn tick(w: &mut World, _: &Input, unkept: &bool) {
        let seeds = [collide::Seed::VersionUnkept, collide::Seed::Unaudited];
        let seeds = &seeds[..2 * usize::from(*unkept)];
        let level = |height: fn([i32; 2]) -> f32, version| {
            let origin = Vec3::new(-0.5, 0.0, -0.5);
            let field = collide::Heightfield::new(OWNER, 1, origin, 1.0, [0, 0], [1, 1], height);
            field.versioned(version).seeded(seeds)
        };
        let (a, b): (Field, Field) = (level(|_| 0.0, 0), level(|_| 10.0, 1));
        let sources: Vec<&dyn Changes> = (levels(w.tick().0).unwrap_or_default().chars())
            .map(|n| if n == 'A' { &a as &dyn Changes } else { &b })
            .collect();
        let list = touching::update_with(w, &sources);
        hear(w, &list);
    }
}

/// The two replacements, live and across a rollback, a load and a fork; and an
/// update shown what the one before it was shown looks at nothing, where one
/// shown a replacement looks at the sensor again.
fn heights(unkept: bool, seeds: &[Seed]) -> Check {
    let script = Script {
        ticks: 12,
        shown: levels,
        heard: levels_heard,
    };
    scripted::<Heights>(unkept, seeds, &script)?;
    let mut sim = Sim::new::<Heights>(unkept, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    for t in 0..script.ticks {
        sim.step(1);
        let done = sim.edit(|w| {
            let done = work(w).0;
            reset_work(w);
            done
        });
        let still = done.looked == 0 && done.pairs == 0;
        ensure!(
            still == REPEATS.contains(&t) || cfg!(not(debug_assertions)),
            "shown {:?}, the update at tick {t} looked at {} and tested {} pairs",
            levels(t),
            done.looked,
            done.pairs
        );
    }
    Ok(())
}

#[test]
fn a_heightfield_replaced_by_another_on_its_grid_ends_its_pairs() {
    heights(false, &[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_heightfield_known_without_its_version_is_refused() {
    refused(heights(true, &[]), "the update at tick 1 heard []");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_update_that_looks_again_at_what_it_was_shown_before_is_refused() {
    refused(
        heights(false, &[Seed::LooksAtAll]),
        "the update at tick 2 looked at",
    );
}
