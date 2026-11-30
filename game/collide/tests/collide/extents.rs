//! Check 3: extents follow colliders. With k of N colliders changed (turned,
//! reshaped or moved onto other layers) a tick's refresh writes at most k
//! extents and k layer masks and reads at most 2k rows, at N = 1,000 and 64,000;
//! with none changed it reads and writes nothing. After a restore, a load and a
//! fork the index answers as a continuous run does, and as a world built fresh.

use super::queries::survey;
#[cfg(debug_assertions)]
use super::refused;
use super::{registration, reset_work, work, Check};
use exact_game_collide::{self as collide, Collider, Seed, Shape};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_spatial::{Extent, Layers, Spatial};

/// A lattice of colliders, `changed` of which change every tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Lattice {
    pub colliders: u32,
    pub changed: u32,
}

/// The `i`th collider of a lattice, and where it is.
fn slot(i: u32, side: u32) -> (Collider, Pose) {
    let shape = match i % 3 {
        0 => Shape::Sphere { radius: 0.4 },
        1 => Shape::Capsule {
            radius: 0.3,
            half_height: 0.4,
        },
        _ => Shape::Box {
            half: Vec3::new(0.5, 0.3, 0.2),
        },
    };
    let at = Vec3::new(
        (i % side) as f32 * 3.0 - 30.0,
        (i / side % side) as f32 * 3.0 - 30.0,
        (i / (side * side)) as f32 * 3.0,
    );
    let pose = Pose {
        translation: at,
        rotation: Quat::from_axis_angle(Vec3::new(0.0, 0.6, 0.8), i as f32 * 0.37),
        ..Pose::IDENTITY
    };
    (Collider::new(shape), pose)
}

fn side(n: u32) -> u32 {
    (n as f64).cbrt().ceil() as u32
}

pub struct Changing;

impl Game for Changing {
    type Args = Lattice;
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, l: &Lattice) {
        for i in 0..l.colliders {
            let (c, pose) = slot(i, side(l.colliders));
            w.spawn((Transform(pose), c));
        }
    }
    fn tick(w: &mut World, _: &Input, l: &Lattice) {
        let t = w.tick().0 as u32;
        let all: Vec<Entity> = w.query::<&Collider>().iter().map(|r| r.0).collect();
        for j in 0..l.changed {
            let e = all[((j * 7919 + t * 104_729) % l.colliders) as usize];
            match (j + t) % 3 {
                0 => {
                    let mut pose = w.require_mut::<Transform>(e);
                    pose.0.rotation = pose.0.rotation * Quat::from_axis_angle(Vec3::Z, 0.3);
                }
                1 => {
                    let mut c = w.require_mut::<Collider>(e);
                    c.shape = match c.shape {
                        Shape::Sphere { radius } => Shape::Sphere {
                            radius: radius * 1.01,
                        },
                        Shape::Capsule {
                            radius,
                            half_height,
                        } => Shape::Capsule {
                            radius,
                            half_height: half_height * 1.01,
                        },
                        Shape::Box { half } => Shape::Box { half: half * 1.01 },
                        other => other,
                    };
                }
                _ => {
                    let mut c = w.require_mut::<Collider>(e);
                    c.on = c.on.rotate_left(1);
                }
            }
        }
        w.propagate();
        let _ = collide::of(w);
    }
}

/// The refresh of one tick that changes `changed` colliders, counted.
fn counted(n: u32, changed: u32, seeds: &[Seed]) -> Result<collide::Work, String> {
    let mut sim = Sim::new::<Changing>(
        Lattice {
            colliders: n,
            changed,
        },
        1,
        Identity::default(),
    )
    .map_err(|e| format!("{e:?}"))?;
    #[cfg(debug_assertions)]
    sim.edit(|w| seeds.iter().for_each(|s| collide::inject(w, *s)));
    #[cfg(not(debug_assertions))]
    let _ = seeds;
    sim.step(3);
    sim.edit(|w| reset_work(w));
    sim.step(1);
    Ok(sim.edit(|w| work(w)))
}

fn law(seeds: &[Seed]) -> Check {
    if !cfg!(debug_assertions) {
        return Ok(());
    }
    for n in [1_000, 64_000] {
        for k in [0, 16] {
            let done = counted(n, k, seeds)?;
            eprintln!("{n} colliders, {k} changed: {done:?}");
            let k = u64::from(k);
            ensure!(
                done.extents <= k && done.layers <= k && done.rows <= 2 * k,
                "at {n} colliders with {k} changed the refresh did {done:?}: past {k} extents, \
                 {k} layer masks or {} rows",
                2 * k
            );
            ensure!(
                k == 0 || done.extents > 0,
                "at {n} colliders with {k} changed the refresh wrote no extent"
            );
        }
    }
    Ok(())
}

#[test]
fn extents_follow_what_changed() {
    law(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_extent_written_every_ask_is_refused() {
    refused(law(&[Seed::ExtentEveryAsk]), "past 16 extents");
}

/// Every collider's extent, and the answers to the survey.
type State = (Vec<(Entity, Extent)>, Vec<u64>);

/// The state, after proving the index equals one rebuilt.
fn state(sim: &mut Sim, what: &str) -> Result<State, String> {
    sim.edit(|w| {
        let answers = survey(w);
        ensure!(
            Spatial::rebuilt_equals(w),
            "{what}: the spatial index is not the one rebuilt from the world"
        );
        let mut extents = Vec::new();
        w.query::<&Extent>()
            .for_each_entity(|e, x| extents.push((e, *x)));
        Ok((extents, answers))
    })
}

#[test]
fn a_restore_a_load_and_a_fork_answer_as_a_world_built_fresh() {
    let l = Lattice {
        colliders: 2_000,
        changed: 40,
    };
    let mut a = Sim::new::<Changing>(l, 1, Identity::default()).unwrap();
    let mut seen = vec![state(&mut a, "at the start").unwrap()];
    for t in 1..=24 {
        a.step(1);
        seen.push(state(&mut a, &format!("at tick {t}")).unwrap());
    }
    let mut b = Sim::new::<Changing>(l, 1, Identity::default()).unwrap();
    b.hold_confirmation();
    b.step(6);
    let checkpoint = b.checkpoint();
    b.step(8);
    b.restore(&checkpoint).unwrap();
    for (t, then) in seen.iter().enumerate().take(15).skip(6) {
        let now = state(&mut b, &format!("at tick {t} after the restore")).unwrap();
        assert!(
            now == *then,
            "at tick {t} after the restore the answers differ"
        );
        b.step(1);
    }
    let mut fork = b
        .fork(ForkBudget {
            ticks: 20,
            bytes: 0,
        })
        .unwrap();
    let mut loaded = Sim::load::<Changing>(&b.save()).unwrap();
    for (t, then) in seen.iter().enumerate().take(24).skip(15) {
        for (sim, what) in [
            (&mut b, "a restore"),
            (&mut fork, "a fork"),
            (&mut loaded, "a load"),
        ] {
            let now = state(sim, &format!("at tick {t} after {what}")).unwrap();
            assert!(now == *then, "at tick {t} after {what} the answers differ");
            sim.step(1);
        }
    }
    // A world built fresh: every collider and transform written anew, before
    // anything asks.
    let mut fresh = Sim::new::<Changing>(l, 1, Identity::default()).unwrap();
    let written: Vec<(Entity, Collider, Transform)> = loaded.edit(|w| {
        let mut out = Vec::new();
        w.query::<(&Collider, &Transform)>()
            .for_each_entity(|e, (c, t)| out.push((e, *c, *t)));
        out
    });
    fresh.edit(|w| {
        for (e, c, t) in &written {
            w.insert(*e, *c);
            w.insert(*e, *t);
        }
        w.propagate();
    });
    let built = state(&mut fresh, "built fresh").unwrap();
    assert!(
        built.1 == seen[24].1,
        "a world built fresh answers differently from a continuous run"
    );
    assert!(
        built.0 == seen[24].0,
        "a world built fresh has other extents"
    );
}

/// Forty balls in a row, an entity with a transform alone, and one a game put
/// in the spatial index itself (an extent and layers, no collider). A script
/// takes off what the crate derives and gives what a game gives, by tick, after
/// the tick's refresh: so a save at the end of a tick falls between a change and
/// the refresh that follows it.
pub struct Removing;

fn index(i: u32) -> Entity {
    Entity {
        index: i,
        generation: 0,
    }
}

/// The extent and layers a game gives the entities it indexes itself.
const OWN: Extent = Extent {
    half: Vec3::new(1.0, 0.75, 0.5),
};
const OWN_LAYERS: Layers = Layers(4);

fn ball() -> Collider {
    Collider::new(Shape::Sphere { radius: 0.5 })
}

impl Game for Removing {
    type Args = ();
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, _: &()) {
        for i in 0..40 {
            let pose = Pose {
                translation: Vec3::new(i as f32 * 2.0, 0.0, 0.0),
                ..Pose::IDENTITY
            };
            w.spawn((Transform(pose), ball()));
        }
        w.spawn((Transform(Pose::IDENTITY),));
        let above = Pose {
            translation: Vec3::new(0.0, 10.0, 0.0),
            ..Pose::IDENTITY
        };
        w.spawn((Transform(above), OWN, OWN_LAYERS));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        w.propagate();
        let _ = collide::of(w);
        match w.tick().0 {
            2 => {
                w.remove::<Extent>(index(5));
            }
            3 => {
                w.remove::<Layers>(index(6));
            }
            4 => {
                w.remove::<Collider>(index(7));
            }
            5 => {
                w.insert(index(40), OWN);
                w.insert(index(40), OWN_LAYERS);
            }
            6 => {
                w.despawn(index(9));
                w.remove::<Collider>(index(8));
            }
            7 => w.insert(index(8), ball()),
            8 => w.insert(index(40), ball()),
            9 => {
                w.remove::<Collider>(index(40));
            }
            _ => {}
        }
    }
}

/// Every entity's extent and layers, the survey's answers, and the index proved
/// equal to one rebuilt.
type Kept = (Vec<(Entity, Extent)>, Vec<(Entity, Layers)>, Vec<u64>);

fn kept(sim: &mut Sim, what: &str) -> Result<Kept, String> {
    let (extents, answers) = state(sim, what)?;
    let mut layers = Vec::new();
    sim.edit(|w| {
        w.query::<&Layers>()
            .for_each_entity(|e, l| layers.push((e, *l)))
    });
    Ok((extents, layers, answers))
}

/// A run of the script, its state after each tick (refreshed), and a run loaded
/// from the save at the end of every tick (taken before that refresh), which
/// must answer alike from there on.
fn removals(seeds: &[Seed]) -> Check {
    let mut run = Sim::new::<Removing>((), 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    #[cfg(debug_assertions)]
    run.edit(|w| seeds.iter().for_each(|s| collide::inject(w, *s)));
    #[cfg(not(debug_assertions))]
    let _ = seeds;
    let (mut seen, mut saves) = (Vec::new(), Vec::new());
    for t in 0..11 {
        run.step(1);
        saves.push(run.save());
        seen.push(kept(&mut run, &format!("at tick {t}"))?);
    }
    let extent = |t: usize, e: u32| seen[t].0.iter().find(|(x, _)| x.index == e).map(|x| x.1);
    let layers = |t: usize, e: u32| seen[t].1.iter().find(|(x, _)| x.index == e).map(|x| x.1);
    let (has, layered) = (
        |t: usize, e: u32| extent(t, e).is_some(),
        |t: usize, e: u32| layers(t, e).is_some(),
    );
    for t in 0..11 {
        ensure!(
            extent(t, 41) == Some(OWN) && layers(t, 41) == Some(OWN_LAYERS),
            "after tick {t}, the extent and layers a game gave 41, which has no collider, are \
             {:?} and {:?}, not its own",
            extent(t, 41),
            layers(t, 41)
        );
    }
    ensure!(has(2, 5), "after tick 2 took its extent off, 5 has none");
    ensure!(
        layered(3, 6),
        "after tick 3 took its layers off, 6 has none"
    );
    ensure!(
        !has(4, 7) && !layered(4, 7),
        "after tick 4 took its collider off, 7 keeps its extent or layers"
    );
    ensure!(
        extent(5, 40) == Some(OWN) && layers(5, 40) == Some(OWN_LAYERS),
        "after tick 5 gave 40, which has no collider, an extent and layers, they are {:?} and \
         {:?}",
        extent(5, 40),
        layers(5, 40)
    );
    ensure!(
        !has(6, 8) && has(7, 8) && !has(6, 9),
        "8's extent does not follow its collider off and on, or 9's outlives it"
    );
    // Ball 0 is the same collider at the same place.
    ensure!(
        extent(8, 40) == extent(8, 0) && layers(8, 40) == Some(Layers(1)),
        "after tick 8 gave 40 a collider, its extent and layers are {:?} and {:?}, not its \
         collider's",
        extent(8, 40),
        layers(8, 40)
    );
    ensure!(
        !has(9, 40) && !layered(9, 40),
        "after tick 9 took off 40's collider, it keeps the extent or layers the crate gave it"
    );
    for (k, save) in saves.iter().enumerate() {
        let mut loaded = Sim::load::<Removing>(save).map_err(|e| format!("{e:?}"))?;
        #[cfg(debug_assertions)]
        loaded.edit(|w| seeds.iter().for_each(|s| collide::inject(w, *s)));
        for (t, then) in seen.iter().enumerate().skip(k) {
            if t > k {
                loaded.step(1);
            }
            let now = kept(&mut loaded, &format!("at tick {t} loaded at {k}"))?;
            ensure!(
                now == *then,
                "at tick {t}, a run loaded at the end of tick {k} answers differently from \
                 the run"
            );
        }
    }
    Ok(())
}

#[test]
fn the_crate_takes_off_only_what_it_derived_in_a_run_and_after_a_load() {
    removals(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_refresh_that_ignores_removals_is_refused() {
    refused(removals(&[Seed::RemovalsIgnored]), "after tick 2");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_refresh_that_takes_off_every_extent_without_a_collider_is_refused() {
    refused(removals(&[Seed::StraysRemoved]), "which has no collider");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_crate_that_knows_what_it_derived_outside_saved_state_is_refused() {
    refused(
        removals(&[Seed::DerivedOutsideSaved]),
        "loaded at the end of tick 4",
    );
}

#[test]
fn a_caught_refusal_during_refresh_still_cleans_up_later_removals() {
    struct Bare;
    impl Game for Bare {
        type Args = ();
        fn registration() -> Registration {
            registration()
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }

    let mut sim = Sim::new::<Bare>((), 1, Identity::default()).unwrap();
    let a = sim.edit(|w| {
        let a = w.spawn((
            Transform(Pose::IDENTITY),
            Collider::new(Shape::Sphere { radius: 0.5 }),
        ));
        w.propagate();
        collide::refresh(w);
        assert!(w.has::<Extent>(a) && w.has::<Layers>(a));
        a
    });
    sim.edit(|w| {
        let b = w.spawn((
            Transform(Pose::IDENTITY),
            Collider::new(Shape::Sphere { radius: -1.0 }),
        ));
        w.propagate();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            collide::refresh(w);
        }));
        assert!(caught.is_err(), "invalid collider should be refused");
        assert!(w.despawn(b));
        collide::refresh(w);
        w.remove::<Collider>(a);
        collide::refresh(w);
        assert!(!w.has::<Extent>(a), "stranded Extent on {a}");
        assert!(!w.has::<Layers>(a), "stranded Layers on {a}");
        assert!(Spatial::rebuilt_equals(w));
    });
    let mut loaded = Sim::load::<Bare>(&sim.save()).unwrap();
    loaded.edit(|w| {
        collide::refresh(w);
        assert!(!w.has::<Extent>(a));
        assert!(!w.has::<Layers>(a));
        assert!(Spatial::rebuilt_equals(w));
    });
    assert_eq!(sim.hash(), loaded.hash());
}
