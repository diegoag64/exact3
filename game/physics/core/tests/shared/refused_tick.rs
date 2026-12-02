//! A step past a limit (LLP 1188 D2, D7; D8, refusal and cold progress), with a game
//! edit, a kinematic target and a strike on each of two islands staged. Past a resident
//! or the scratch capacity it is refused: the time, the poses, the pending input and
//! every saved byte are as they were, the refusal is the same whichever island was made
//! first, and once the limit is restored the world continues as one never refused. Past
//! the output limit, `max_impacts`, it is accepted: the bodies move alike in either
//! island order, the strikes published are the first `max_impacts` in canonical order,
//! and nothing past them is written.
use super::*;

type Lower = fn(&mut Limits);

/// Two resident capacities and the scratch capacity, each below the scene's need.
const LOWERED: [(&str, Lower); 3] = [
    ("max_manifolds", |l| l.max_manifolds = 1),
    ("max_scratch_bytes", |l| l.max_scratch_bytes = 1),
    ("max_touching_pairs", |l| l.max_touching_pairs = 1),
];

type Attempted = Result<StepReport, StepError>;
/// A step as the tick takes it, given the prescribed wall.
type Attempt = fn(&mut World, Entity) -> Attempted;

struct Staged {
    sim: Sim,
    wall: Entity,
    /// The floor, the wall and its ball, then each stack and the ball that strikes it,
    /// the stack at the origin first: a body has one place whichever island was made
    /// first.
    bodies: Vec<Entity>,
    /// The save with the edit and the target staged and the limits as the scene set them.
    staged: Vec<u8>,
}

/// Two stacks of two on a floor, made in either order, a swept ball beside each and a
/// ball beside a kinematic wall. One accepted tick publishes their contacts; then a
/// push on one stack, a target that drives the wall into its ball and a throw of each
/// swept ball at its stack, the origin's from nearer, are staged.
fn staged(reverse: bool) -> Staged {
    let mut sim = scene();
    let (wall, bodies) = sim.edit(|w| {
        let floor = floor(w);
        let at = |i| if (i == 0) == reverse { 5. } else { 0. };
        let mut stacks = Vec::new();
        for i in 0..2 {
            let low = body(w, at(i), 0.5, 2, block(0.5, 0.5));
            stacks.push(vec![low, body(w, at(i), 1.5, 2, block(0.5, 0.5))]);
        }
        let wall = body(w, -9., 1., 1, block(1., 1.));
        let beside = body(w, -7., 1., 2, circle(1.));
        for (i, stack) in stacks.iter_mut().enumerate() {
            let gap = if at(i) == 0. { 0.1 } else { 0.3 };
            let ball = body(w, at(i) + 0.75 + gap, 1.5, 2, circle(0.25));
            select_sweep(w, ball, true);
            stack.push(ball);
        }
        if reverse {
            stacks.reverse();
        }
        let mut bodies = vec![floor, wall, beside];
        bodies.extend(stacks.into_iter().flatten());
        (wall, bodies)
    });
    sim.step(1);
    sim.edit(|w| {
        let mut pose = w.require::<Transform>(wall).0;
        pose.translation.x += 1.;
        w.insert(wall, KinematicTarget { active: 1, pose });
        velocity(w, bodies[4], -2., 0.);
        for ball in [bodies[5], bodies[8]] {
            velocity(w, ball, -30., 0.);
        }
    });
    let staged = sim.save();
    Staged {
        sim,
        wall,
        bodies,
        staged,
    }
}

/// The pages copied so far, as development counts them: by the store, and by the
/// physics maps and their directories, the counters the idle-page law sums. A release
/// build counts nothing.
fn copied_pages(sim: &Sim) -> [u64; 2] {
    #[cfg(debug_assertions)]
    let maps = {
        let w = sim.world();
        let hot = &w.resource::<tier::Impulses>().0;
        let cold = &w.resource::<tier::Metas>().0;
        let touching = &w.resource::<TouchingSet>().0;
        let baseline = &w.resource::<BaselineTouchingSet>().0;
        [
            hot.work(),
            hot.directory_work(),
            cold.work(),
            cold.directory_work(),
            touching.work(),
            touching.directory_work(),
            baseline.work(),
            baseline.directory_work(),
        ]
        .iter()
        .map(|work| work.counters().pages_copied())
        .sum()
    };
    #[cfg(not(debug_assertions))]
    let maps = 0;
    [sim.counters().pages_copied(), maps]
}

/// Lowers a limit, attempts the step and names what the refusal changed.
fn refused(scene: &mut Staged, lower: Lower, attempt: Attempt) -> (StepError, Vec<&'static str>) {
    let Staged {
        sim, wall, bodies, ..
    } = scene;
    let wall = *wall;
    sim.edit(|w| lower(&mut w.resource_mut::<Limits>()));
    let observe = |sim: &Sim| {
        let w = sim.world();
        let poses: Vec<_> = bodies
            .iter()
            .map(|e| w.get::<Transform>(*e).unwrap().0)
            .collect();
        let input = w.get::<KinematicTarget>(wall).map(|target| *target);
        (sim.tick(), poses, input, sim.save())
    };
    let before = observe(sim);
    // A held checkpoint shares every page, so any write is a counted copy.
    let held = sim.checkpoint();
    let copied = copied_pages(sim);
    let error = sim
        .edit(|w| attempt(w, wall))
        .expect_err("the lowered limit refuses the step");
    let [pages, map_pages] = copied_pages(sim);
    drop(held);
    let after = observe(sim);
    let mut changed = Vec::new();
    for (name, differs) in [
        ("time", before.0 != after.0),
        ("poses", before.1 != after.1),
        ("input", before.2 != after.2),
        ("save", before.3 != after.3),
        ("pages", pages != copied[0]),
        ("map pages", map_pages != copied[1]),
    ] {
        if differs {
            changed.push(name);
        }
    }
    (error, changed)
}

#[test]
fn a_refusal_past_each_capacity_writes_nothing_in_either_island_order() {
    for (field, lower) in LOWERED {
        let mut errors = Vec::new();
        for reverse in [false, true] {
            let mut scene = staged(reverse);
            let (error, changed) = refused(&mut scene, lower, |w, _| step(w));
            assert!(
                matches!(error, StepError::Capacity { field: named, required, limit }
                    if named == field && required > limit),
                "{field}, reverse {reverse}: {error:?}"
            );
            assert!(
                changed.is_empty(),
                "{field}, reverse {reverse}: {changed:?}"
            );
            errors.push(error);
            // The amended batch: the limit restored, the staged tick runs as in a
            // world that was never refused.
            let mut clean = Sim::load::<Scene>(&scene.staged).unwrap();
            let original = *clean.world().resource::<Limits>();
            scene.sim.edit(|w| *w.resource_mut::<Limits>() = original);
            assert_eq!(scene.sim.save(), scene.staged, "{field}, reverse {reverse}");
            for tick in 0..20 {
                clean.step(1);
                scene.sim.step(1);
                assert_eq!(
                    scene.sim.save(),
                    clean.save(),
                    "{field}, reverse {reverse}, tick {tick}"
                );
            }
            let moved = scene.sim.world().require::<Transform>(scene.wall).0;
            assert!(moved.translation.x > -8.5, "the target was consumed");
        }
        assert_eq!(errors[0], errors[1], "{field}");
    }
}

/// D6's seeds at the step's boundary: a target staged straight into the pose is a saved
/// write, and a target a refused step clears is consumed input. The witness names each.
#[test]
fn seeded_writes_before_a_refusal_are_seen() {
    let direct: Attempt = |w, wall| {
        let target = *w.require::<KinematicTarget>(wall);
        w.insert(wall, Transform(target.pose));
        step(w)
    };
    let consumed: Attempt = |w, wall| {
        let result = step(w);
        if result.is_err() {
            w.insert(wall, KinematicTarget::default());
        }
        result
    };
    for (field, lower) in LOWERED {
        let (_, changed) = refused(&mut staged(false), lower, direct);
        assert!(
            changed.contains(&"poses") && changed.contains(&"save"),
            "{field}: {changed:?}"
        );
        assert!(!changed.contains(&"input"), "{field}: {changed:?}");
        let (_, changed) = refused(&mut staged(false), lower, consumed);
        assert!(
            changed.contains(&"input") && changed.contains(&"save"),
            "{field}: {changed:?}"
        );
        assert!(!changed.contains(&"poses"), "{field}: {changed:?}");
    }
}

/// A shared manifold's impulse written and restored before the refused step: every
/// saved byte is as it was, and the map copied the row's page to take the write.
#[cfg(debug_assertions)]
#[test]
fn seeded_write_restored_before_a_refusal_is_seen_by_its_copied_page() {
    let restored: Attempt = |w, _| {
        {
            let map = &mut w.resource_mut::<tier::Impulses>().0;
            let (key, held) = map.iter().next().map(|(key, row)| (*key, *row)).unwrap();
            let mut written = held;
            written.jn[0] += 1.;
            map.insert(key, written);
            map.insert(key, held);
        }
        step(w)
    };
    for (field, lower) in LOWERED {
        let (_, changed) = refused(&mut staged(false), lower, restored);
        assert_eq!(changed, ["map pages"], "{field}");
    }
}
/// What an accepted step left: each body's row and each published strike, its parts
/// named by place, and the strikes the step reported as dropped.
#[derive(Debug, PartialEq)]
struct Left {
    rows: Vec<(Pose, tier::Velocity)>,
    strikes: Vec<(usize, usize, Impact)>,
    dropped: u64,
}

/// Takes the staged step at an impact limit.
fn struck(reverse: bool, max_impacts: u32, attempt: Attempt) -> (Staged, Left) {
    let mut scene = staged(reverse);
    let wall = scene.wall;
    scene
        .sim
        .edit(|w| {
            w.resource_mut::<Limits>().max_impacts = max_impacts;
            attempt(w, wall)
        })
        .expect("a step past the impact limit is accepted");
    let dropped = tool_report(&mut scene.sim).impacts_over_capacity;
    let w = scene.sim.world();
    let place = |key: EntityKey| {
        let part = key.to_entity();
        scene.bodies.iter().position(|e| *e == part).unwrap()
    };
    let left = Left {
        rows: scene
            .bodies
            .iter()
            .map(|e| {
                (
                    w.require::<Transform>(*e).0,
                    *w.require::<tier::Velocity>(*e),
                )
            })
            .collect(),
        strikes: w
            .resource::<Impacts>()
            .iter()
            .map(|i| {
                let unplaced = Impact {
                    low: EntityKey::default(),
                    high: EntityKey::default(),
                    ..*i
                };
                (place(i.low), place(i.high), unplaced)
            })
            .collect(),
        dropped,
    };
    (scene, left)
}

/// Takes the staged step at an impact limit in both island orders and names what
/// departs from D7's truncation of the two strikes.
fn truncated(limit: usize, attempt: Attempt) -> Vec<&'static str> {
    let mut found = Vec::new();
    let mut lefts = Vec::new();
    for reverse in [false, true] {
        let (mut whole, all) = struck(reverse, limits().max_impacts, |w, _| step(w));
        // The origin's ball strikes its stack's top box first, then the other its own.
        let places: Vec<_> = all.strikes.iter().map(|s| (s.0, s.1)).collect();
        assert_eq!((places, all.dropped), (vec![(4, 5), (7, 8)], 0));
        let (cut, left) = struck(reverse, limit as u32, attempt);
        if left.strikes != all.strikes[..limit] {
            found.push("prefix");
        }
        if left.dropped != (all.strikes.len() - limit) as u64 {
            found.push("dropped");
        }
        if left.rows != all.rows {
            found.push("rows");
        }
        // Nothing past the prefix is written: the save is the whole step's with the
        // limit and the list cut to it.
        whole.sim.edit(|w| {
            w.resource_mut::<Limits>().max_impacts = limit as u32;
            let kept = w.resource::<Impacts>().as_slice()[..limit].to_vec();
            *w.resource_mut::<Impacts>() = Impacts::new(kept).unwrap();
        });
        if cut.sim.save() != whole.sim.save() {
            found.push("save");
        }
        lefts.push(left);
    }
    if lefts[0] != lefts[1] {
        found.push("order");
    }
    found
}

#[test]
fn a_step_past_the_impact_limit_is_not_refused_and_publishes_the_first_strikes() {
    for limit in 0..=2 {
        let found = truncated(limit, |w, _| step(w));
        assert!(found.is_empty(), "limit {limit}: {found:?}");
    }
}

/// Seeds at the step's boundary, each one strike past a limit of one: the last strikes
/// kept in place of the first, a strike written past the limit, and the strike of the
/// part made first kept in place of the earliest.
#[test]
fn seeded_truncations_of_the_strikes_are_seen() {
    /// Steps with every strike published and keeps those `keep` chooses.
    fn kept(w: &mut World, keep: fn(Vec<Impact>, usize) -> Vec<Impact>) -> Attempted {
        let limit = w.resource::<Limits>().max_impacts;
        w.resource_mut::<Limits>().max_impacts = limits().max_impacts;
        let report = step(w)?;
        w.resource_mut::<Limits>().max_impacts = limit;
        let all = w.resource::<Impacts>().as_slice().to_vec();
        *w.resource_mut::<Impacts>() = Impacts::new(keep(all, limit as usize))?;
        Ok(report)
    }
    let last: Attempt = |w, _| kept(w, |all, limit| all[all.len() - limit..].to_vec());
    let found = truncated(1, last);
    assert!(
        found.contains(&"prefix") && !found.contains(&"rows"),
        "{found:?}"
    );
    let past: Attempt = |w, _| kept(w, |all, limit| all[..limit + 1].to_vec());
    let found = truncated(1, past);
    assert!(
        found.contains(&"save") && !found.contains(&"order"),
        "{found:?}"
    );
    let first_made: Attempt = |w, _| {
        kept(w, |mut all, limit| {
            all.sort_by_key(|i| i.high);
            all[..limit].to_vec()
        })
    };
    let found = truncated(1, first_made);
    assert!(
        found.contains(&"order") && !found.contains(&"rows"),
        "{found:?}"
    );
}
