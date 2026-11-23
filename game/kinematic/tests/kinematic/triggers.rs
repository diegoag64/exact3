//! Check 5: a script moves things in and out of sensors; each pair's `Began`
//! and `Ended` comes exactly once, in order; a save in the middle, loaded,
//! continues to the same lists, and a rollback of eight ticks returns the same
//! lists the second time. And an update's work follows what moved.

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, registration, reset_work, text, work, Check, Few};
use exact_game_collide::{self as collide, Collider, Contacts, Phase, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, touching, Limits, Seed};

pub mod heard {
    use exact_game_core::{Data, Entity};

    /// A contact as a resource holds it.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
    pub struct Pair {
        pub low: Entity,
        pub high: Entity,
        pub began: bool,
    }

    /// The contacts of the last update, and its tick.
    #[derive(Clone, Debug, Default, PartialEq, Data)]
    pub struct Heard {
        pub tick: u64,
        #[data(owned)]
        pub list: Vec<Pair>,
    }

    exact_game_core::components! { resources: [Heard] }
}

use heard::{Heard, Pair};

fn at(x: f32, y: f32) -> Transform {
    Transform(Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    })
}

/// Three sensors (a box touching the first layer, a ball, a box), and six balls
/// that touch no layer themselves, parked far apart, moved in and out of them by
/// tick.
pub struct Doors;

/// Where each of the six movers is from a tick on, or a change of its layers
/// (`on`), or the third sensor's despawn.
enum Step {
    Move(usize, f32, f32),
    Layers(usize, u32),
    DespawnThird,
}

fn script(t: u64) -> Vec<Step> {
    use Step::*;
    match t {
        2 => vec![Move(0, 0.5, 0.0)],
        4 => vec![Move(1, -0.5, 0.5), Move(2, 0.0, -1.0)],
        6 => vec![Move(0, 0.0, 30.0)],
        9 => vec![Move(3, 20.0, 0.0)],
        10 => vec![Move(3, 20.0, 30.0), Move(4, 40.0, 0.0)],
        12 => vec![DespawnThird],
        14 => vec![Move(5, 1.0, 1.0)],
        16 => vec![Layers(5, 2)],
        18 => vec![Move(1, -5.0, 30.0)],
        20 => vec![Layers(5, 1)],
        _ => vec![],
    }
}

impl Game for Doors {
    type Args = ();
    fn registration() -> Registration {
        registration::<Few>().list(heard::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Heard::default());
        touching::begin(w);
        let door = Shape::Box {
            half: Vec3::splat(2.0),
        };
        w.spawn((at(0.0, 0.0), Collider::sensor(door).touches(1)));
        w.spawn((
            at(20.0, 0.0),
            Collider::sensor(Shape::Sphere { radius: 1.5 }),
        ));
        w.spawn((
            at(40.0, 0.0),
            Collider::sensor(Shape::Box { half: Vec3::ONE }),
        ));
        for i in 0..6 {
            let ball = Collider::new(Shape::Sphere { radius: 0.5 }).touches(0);
            w.spawn((at(i as f32 * 5.0, 100.0), ball));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let t = w.tick().0;
        let movers: Vec<Entity> = (3..9).map(entity).collect();
        for step in script(t) {
            match step {
                Step::Move(i, x, y) => w.require_mut::<Transform>(movers[i]).0 = at(x, y).0,
                Step::Layers(i, on) => w.require_mut::<Collider>(movers[i]).on = on,
                Step::DespawnThird => {
                    w.despawn(entity(2));
                }
            }
        }
        if t.is_multiple_of(2) {
            let list = touching::update(w);
            *w.resource_mut::<Heard>() = heard_of(t, &list);
        }
    }
}

fn entity(index: u32) -> Entity {
    Entity {
        index,
        generation: 0,
    }
}

fn heard_of(tick: u64, list: &Contacts) -> Heard {
    Heard {
        tick,
        list: list
            .iter()
            .map(|c| Pair {
                low: c.low,
                high: c.high,
                began: c.phase == Phase::Began,
            })
            .collect(),
    }
}

/// What each update should hear, by its tick.
fn expected(t: u64) -> Vec<Pair> {
    let pair = |s: u32, m: u32, began: bool| Pair {
        low: entity(s),
        high: entity(m),
        began,
    };
    match t {
        2 => vec![pair(0, 3, true)],
        4 => vec![pair(0, 4, true), pair(0, 5, true)],
        6 => vec![pair(0, 3, false)],
        10 => vec![pair(2, 7, true)],
        12 => vec![pair(2, 7, false)],
        14 => vec![pair(0, 8, true)],
        16 => vec![pair(0, 8, false)],
        18 => vec![pair(0, 4, false)],
        20 => vec![pair(0, 8, true)],
        _ => vec![],
    }
}

/// The last update's list after each of `ticks` steps.
fn heard(sim: &mut Sim, ticks: u64) -> Vec<Heard> {
    (0..ticks)
        .map(|_| {
            sim.step(1);
            sim.world().resource::<Heard>().clone()
        })
        .collect()
}

fn script_run(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Doors>((), 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    let lists = heard(&mut sim, 22);
    for (t, h) in lists.iter().enumerate() {
        let t = t as u64;
        if t.is_multiple_of(2) {
            ensure!(
                h.tick == t && h.list == expected(t),
                "the update at tick {t} heard {:?}, not {:?}",
                h.list,
                expected(t)
            );
        }
    }
    // A save in the middle, loaded, continues to the same lists.
    let mut a = Sim::new::<Doors>((), 1, Identity::default()).map_err(text)?;
    inject(&mut a, seeds, &[]);
    let _ = heard(&mut a, 11);
    let mut loaded = Sim::load::<Doors>(&a.save()).map_err(text)?;
    inject(&mut loaded, seeds, &[]);
    let after = heard(&mut loaded, 11);
    ensure!(
        after == lists[11..],
        "after a load at tick 11 the lists are {after:?}, not {:?}",
        &lists[11..]
    );
    // A rollback of eight ticks returns the same lists the second time.
    let mut b = Sim::new::<Doors>((), 1, Identity::default()).map_err(text)?;
    inject(&mut b, seeds, &[]);
    b.hold_confirmation();
    let _ = heard(&mut b, 9);
    let checkpoint = b.checkpoint();
    let first = heard(&mut b, 8);
    b.restore(&checkpoint).map_err(text)?;
    let second = heard(&mut b, 8);
    ensure!(
        first == second && first == lists[9..17],
        "after a rollback of eight ticks the lists are {second:?}, not {first:?}"
    );
    // A fork at tick 9 continues to the same lists, and so does its parent.
    let mut c = Sim::new::<Doors>((), 1, Identity::default()).map_err(text)?;
    inject(&mut c, seeds, &[]);
    c.hold_confirmation();
    let _ = heard(&mut c, 9);
    let budget = ForkBudget {
        ticks: 20,
        bytes: 1 << 20,
    };
    let mut fork = c.fork(budget).map_err(text)?;
    let forked = heard(&mut fork, 8);
    ensure!(
        forked == lists[9..17],
        "after a fork at tick 9 the lists are {forked:?}, not {:?}",
        &lists[9..17]
    );
    let parent = heard(&mut c, 8);
    ensure!(
        parent == lists[9..17],
        "after a fork at tick 9 the parent's lists are {parent:?}"
    );
    // So does a load, then a fork of it, then a rollback in the fork.
    let mut loaded = Sim::load::<Doors>(&a.save()).map_err(text)?;
    inject(&mut loaded, seeds, &[]);
    loaded.hold_confirmation();
    let mut fork = loaded.fork(budget).map_err(text)?;
    fork.hold_confirmation();
    let mark = fork.checkpoint();
    let once = heard(&mut fork, 6);
    fork.restore(&mark).map_err(text)?;
    let twice = heard(&mut fork, 6);
    ensure!(
        once == lists[11..17] && twice == once,
        "a fork of a load at tick 11, rolled back, hears {twice:?} after {once:?}, not {:?}",
        &lists[11..17]
    );
    Ok(())
}

#[test]
fn each_pair_begins_and_ends_once_across_a_load_and_a_rollback() {
    script_run(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_what_touched_kept_outside_saved_state_is_refused() {
    refused(script_run(&[Seed::TouchingOutsideSaved]), "after a");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_fork_that_keeps_its_parents_revision_is_refused() {
    refused(
        script_run(&[Seed::ForkKeepsRevision]),
        "after a fork at tick 9",
    );
}

/// A sensor on no layer that touches the first, and a solid on the first that
/// touches none; a solid on no layer that touches the second, and a sensor on
/// the second that touches none. Only one of each pair moves into the other at
/// a time, so a pair is found only by a search from the one that moved.
pub struct Unseen;

fn unseen_script(t: u64) -> Option<(u32, f32)> {
    match t {
        1 => Some((1, 0.5)),
        2 => Some((3, 10.5)),
        3 => Some((1, 3.0)),
        4 => Some((0, 3.0)),
        5 => Some((2, 20.0)),
        6 => Some((1, -10.0)),
        7 => Some((2, 10.2)),
        _ => None,
    }
}

impl Game for Unseen {
    type Args = ();
    fn registration() -> Registration {
        registration::<Few>().list(heard::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Heard::default());
        touching::begin(w);
        let (ball, small) = (Shape::Sphere { radius: 1.0 }, Shape::Sphere { radius: 0.3 });
        w.spawn((at(0.0, 0.0), Collider::sensor(ball).on(0).touches(1)));
        w.spawn((at(3.0, 0.0), Collider::new(small).on(1).touches(0)));
        w.spawn((at(10.0, 0.0), Collider::new(small).on(0).touches(2)));
        w.spawn((at(13.0, 0.0), Collider::sensor(ball).on(2).touches(0)));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let t = w.tick().0;
        if let Some((i, x)) = unseen_script(t) {
            w.require_mut::<Transform>(entity(i)).0 = at(x, 0.0).0;
        }
        let list = touching::update(w);
        *w.resource_mut::<Heard>() = heard_of(t, &list);
    }
}

fn unseen_expected(t: u64) -> Vec<Pair> {
    let pair = |low: u32, high: u32, began: bool| Pair {
        low: entity(low),
        high: entity(high),
        began,
    };
    match t {
        1 => vec![pair(0, 1, true)],
        2 => vec![pair(2, 3, true)],
        3 => vec![pair(0, 1, false)],
        4 => vec![pair(0, 1, true)],
        5 => vec![pair(2, 3, false)],
        6 => vec![pair(0, 1, false)],
        7 => vec![pair(2, 3, true)],
        _ => vec![],
    }
}

const UNSEEN_TICKS: u64 = 10;

/// The script run on, loaded from the save at the end of every tick, and forked
/// at every tick: each hears what was expected at every tick.
fn unseen(seeds: &[Seed], collide_seeds: &[collide::Seed]) -> Check {
    let new = || -> Result<Sim, String> {
        let mut sim = Sim::new::<Unseen>((), 1, Identity::default()).map_err(text)?;
        inject(&mut sim, seeds, collide_seeds);
        sim.hold_confirmation();
        Ok(sim)
    };
    let lists = heard(&mut new()?, UNSEEN_TICKS);
    for (t, h) in lists.iter().enumerate() {
        ensure!(
            h.list == unseen_expected(t as u64),
            "on no layer, the update at tick {t} heard {:?}, not {:?}",
            h.list,
            unseen_expected(t as u64)
        );
    }
    let budget = ForkBudget {
        ticks: 20,
        bytes: 1 << 20,
    };
    for k in 1..UNSEEN_TICKS {
        let mut a = new()?;
        let _ = heard(&mut a, k);
        let mut loaded = Sim::load::<Unseen>(&a.save()).map_err(text)?;
        inject(&mut loaded, seeds, collide_seeds);
        let after = heard(&mut loaded, UNSEEN_TICKS - k);
        ensure!(
            after == lists[k as usize..],
            "on no layer, after a load at tick {k} the lists are {after:?}, not {:?}",
            &lists[k as usize..]
        );
        let mut fork = a.fork(budget).map_err(text)?;
        let forked = heard(&mut fork, UNSEEN_TICKS - k);
        ensure!(
            forked == lists[k as usize..],
            "on no layer, after a fork at tick {k} the lists are {forked:?}, not {:?}",
            &lists[k as usize..]
        );
    }
    Ok(())
}

#[test]
fn a_pair_on_no_layer_is_found_alike_in_a_run_after_a_load_and_in_a_fork() {
    unseen(&[], &[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_pairs_found_through_the_movers_layers_are_refused() {
    refused(unseen(&[Seed::LayeredCandidates], &[]), "on no layer");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_collider_on_no_layer_that_no_search_finds_is_refused() {
    refused(unseen(&[], &[collide::Seed::LayersOfNone]), "on no layer");
}

pub struct Crowded;
pub struct Two;
impl Limits for Two {
    const PAIRS: usize = 2;
}

impl Game for Crowded {
    type Args = ();
    fn registration() -> Registration {
        registration::<Two>()
    }
    fn setup(w: &mut World, _: &()) {
        touching::begin(w);
        w.spawn((
            at(0.0, 0.0),
            Collider::sensor(Shape::Sphere { radius: 3.0 }),
        ));
        for i in 0..3 {
            w.spawn((
                at(i as f32, 0.0),
                Collider::new(Shape::Sphere { radius: 0.2 }),
            ));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        touching::update(w);
    }
}

#[test]
#[should_panic(expected = "raise `Limits::PAIRS`")]
fn a_sensor_touching_past_its_bound_is_refused_by_name() {
    let mut sim = Sim::new::<Crowded>((), 1, Identity::default()).unwrap();
    sim.step(1);
}

/// Sensors every tenth place of a lattice of balls, `moved` of which move each
/// tick between places: in and out of sensors. The sensors are on the second
/// layer and touch the first, so they do not pair with each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Field {
    pub colliders: u32,
    pub moved: u32,
}

pub struct Busy;

fn place(i: u32, side: u32) -> Vec3 {
    Vec3::new((i % side) as f32 * 2.0, (i / side) as f32 * 2.0, 0.0)
}

impl Game for Busy {
    type Args = Field;
    fn registration() -> Registration {
        registration::<Few>()
    }
    fn setup(w: &mut World, f: &Field) {
        touching::begin(w);
        let side = (f.colliders as f64).sqrt() as u32;
        for i in 0..f.colliders {
            let c = match i % 10 {
                0 => Collider::sensor(Shape::Box {
                    half: Vec3::splat(1.5),
                })
                .on(2)
                .touches(1),
                _ => Collider::new(Shape::Sphere { radius: 0.4 }),
            };
            w.spawn((
                Transform(Pose {
                    translation: place(i, side),
                    ..Pose::IDENTITY
                }),
                c,
            ));
        }
    }
    fn tick(w: &mut World, _: &Input, f: &Field) {
        let side = (f.colliders as f64).sqrt() as u32;
        let t = w.tick().0 as u32;
        for j in 0..f.moved {
            // The ball after a sensor, into the sensor on even ticks and out of it
            // on odd ones.
            let i = j * 37 % (f.colliders / 10) * 10 + 1;
            let step = if t.is_multiple_of(2) { -1.0 } else { 0.0 };
            w.require_mut::<Transform>(Entity {
                index: i,
                generation: 0,
            })
            .0
            .translation = place(i, side) + Vec3::new(step, 0.0, 0.0);
        }
        touching::update(w);
    }
}

fn counted(n: u32, moved: u32, seeds: &[Seed]) -> Result<kinematic::Work, String> {
    let mut sim = Sim::new::<Busy>(
        Field {
            colliders: n,
            moved,
        },
        1,
        Identity::default(),
    )
    .map_err(text)?;
    inject(&mut sim, seeds, &[]);
    sim.step(4);
    sim.edit(|w| reset_work(w));
    sim.step(1);
    Ok(sim.edit(|w| work(w).0))
}

/// The most entries of the saved list and of the pairs by their higher entity
/// that finding the pairs of `looked` entities reads, in lists of `pairs`: two
/// searches in each, of at most `log2(pairs + 1) + 1` reads, and the entries
/// found.
fn searched(looked: u64, pairs: u64, found: u64) -> u64 {
    let log = u64::from(u64::BITS - pairs.leading_zeros());
    looked * 4 * (log + 1) + found
}

fn law(seeds: &[Seed]) -> Check {
    if !cfg!(debug_assertions) {
        return Ok(());
    }
    for n in [1_000, 64_000] {
        for k in [0, 16] {
            let done = counted(n, k, seeds)?;
            eprintln!("{n} colliders, {k} moved: {done:?}");
            let k = u64::from(k);
            let most = Few::PAIRS as u64;
            ensure!(
                done.looked <= 2 * k
                    && done.visited <= searched(2 * k, most, 2 * k)
                    && done.pairs <= 8 * k
                    && done.written <= 2 * k
                    && done.published <= most * u64::from(done.written > 0),
                "at {n} colliders with {k} moved an update did {done:?}: past {} looked at, \
                 {} entries read, {} pairs, {} written or {most} published",
                2 * k,
                searched(2 * k, most, 2 * k),
                8 * k,
                2 * k
            );
            ensure!(
                k == 0 || done.written > 0,
                "at {n} colliders nothing changed"
            );
        }
    }
    for n in [256, 2_048] {
        let (still, changed) = crowd(n, seeds)?;
        eprintln!(
            "a sensor touching {n}, one moved within it: {still:?}; one in and out: {changed:?}"
        );
        let pairs = u64::from(n);
        ensure!(
            still.looked <= 1
                && still.visited <= searched(1, pairs, 1)
                && still.pairs <= 2
                && still.written == 0
                && still.published == 0,
            "a sensor touching {n}, one of them moved within it: the update did {still:?}, \
             past 1 looked at, {} entries read, 2 pairs, or a write",
            searched(1, pairs, 1)
        );
        ensure!(
            changed.written == 1 && changed.published <= pairs,
            "a sensor touching {n}, one moved out: the update did {changed:?}"
        );
    }
    Ok(())
}

#[test]
fn an_update_works_in_proportion_to_what_moved() {
    law(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_update_that_looks_at_all_is_refused() {
    refused(law(&[Seed::LooksAtAll]), "past");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_update_that_scans_the_list_for_a_moved_entity_is_refused() {
    refused(law(&[Seed::ScansPartners]), "entries read");
}

/// The most pairs the list holds.
pub struct Most;
impl Limits for Most {
    const PAIRS: usize = touching::MOST;
}

/// A box sensor and `n` small balls in a lattice inside it; on even ticks the
/// first ball moves a little within it, and from tick 6 the second leaves it
/// and comes back.
pub struct Crowd;

impl Game for Crowd {
    type Args = u32;
    fn registration() -> Registration {
        registration::<Most>()
    }
    fn setup(w: &mut World, n: &u32) {
        touching::begin(w);
        let side = (1..).find(|s| s * s * s >= *n).unwrap_or(1);
        let reach = side as f32 * 0.2 + 0.5;
        w.spawn((
            Transform(Pose::IDENTITY),
            Collider::sensor(Shape::Box {
                half: Vec3::splat(reach),
            }),
        ));
        for i in 0..*n {
            let c = Vec3::new(
                (i % side) as f32,
                (i / side % side) as f32,
                (i / (side * side)) as f32,
            );
            let at = (c - Vec3::splat((side - 1) as f32 * 0.5)) * 0.4;
            w.spawn((
                Transform(Pose {
                    translation: at,
                    ..Pose::IDENTITY
                }),
                Collider::new(Shape::Sphere { radius: 0.1 }),
            ));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &u32) {
        let t = w.tick().0;
        let by = if t.is_multiple_of(2) { 0.05 } else { -0.05 };
        w.require_mut::<Transform>(Entity {
            index: 1,
            generation: 0,
        })
        .0
        .translation
        .x += by;
        if t >= 6 {
            let mut second = w.require_mut::<Transform>(Entity {
                index: 2,
                generation: 0,
            });
            second.0.translation.y += if t.is_multiple_of(2) { -100.0 } else { 100.0 };
        }
        touching::update(w);
    }
}

/// The work of an update in which one ball moved within the sensor, and of one
/// in which another left it too.
fn crowd(n: u32, seeds: &[Seed]) -> Result<(kinematic::Work, kinematic::Work), String> {
    let mut sim = Sim::new::<Crowd>(n, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    sim.step(4);
    sim.edit(|w| reset_work(w));
    sim.step(1);
    let still = sim.edit(|w| work(w).0);
    sim.step(2);
    sim.edit(|w| reset_work(w));
    sim.step(1);
    let changed = sim.edit(|w| work(w).0);
    Ok((still, changed))
}
