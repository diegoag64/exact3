//! Bodies: two characters walking into each other stop apart, upright, in a
//! plane, and where one carries a contact volume of its own smaller than its
//! body; one stands on another's head and, with no ground that carries
//! registered, is not carried when it moves; a character whose body is on no
//! layer stops no one and still triggers; `walk_each` walks characters in
//! entity order, whatever order they are given in; and two characters that
//! each carry a contact volume block each other from their first walk, and a
//! run loaded at any tick of a script that changes one of their bodies
//! continues as the run it was saved from.

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, registration, text, Check, Few};
use exact_game_collide::{Collider, Contact, Phase, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{touching, walk, walk_among, walk_each, Body, Character, Seed};
use exact_game_spatial::{self as spatial, Extent, Filter, Layers};

const WORLD: u32 = 1;
const WALKERS: u32 = 2;
const VOLUMES: u32 = 4;
const LANTERNS: u32 = 8;

/// What a scene holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum Scene {
    /// Two characters on a floor, three apart.
    #[default]
    Meet,
    /// The same in the plane `z = 0`, seen from above, with no floor.
    Plane,
    /// The same, the second with a ball of its own a fifth of its radius.
    Volume,
    /// The plane's two, each with a ball of its own on another layer, whose
    /// walks are stopped by bodies alone. Each tick walks them toward each
    /// other, and tick 3 puts the second's body on one more layer.
    Volumes,
    /// One character above another.
    Head,
    /// A character with a body on no layer and a contact volume, a lantern
    /// sensor that touches the volume, and a character that walks through it.
    Masks,
    /// Four characters in the plane, far apart, given at spawn: a box of their
    /// body's size, a smaller box, none, and a ball of their own.
    Kept,
}

pub struct Bodies;

fn at(x: f32, y: f32) -> Transform {
    Transform(Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    })
}

fn walker(plane: bool) -> Character {
    let mut c = Character::new(0.5, 2.0);
    c.touches = WORLD | WALKERS;
    match plane {
        true => c.in_plane(Vec3::Z),
        false => c,
    }
}

impl Game for Bodies {
    type Args = Scene;
    fn registration() -> Registration {
        registration::<Few>()
    }
    fn setup(w: &mut World, scene: &Scene) {
        touching::begin(w);
        let plane = matches!(scene, Scene::Plane | Scene::Volumes | Scene::Kept);
        let floor = Collider::new(Shape::Box {
            half: Vec3::new(20.0, 0.5, 20.0),
        })
        .on(WORLD)
        .touches(0);
        w.spawn((at(0.0, if plane { -100.0 } else { -0.5 }), floor));
        let body = Body { on: WALKERS };
        let y = if plane { 0.0 } else { 1.01 };
        match scene {
            Scene::Head => {
                w.spawn((at(0.0, y), walker(false), body));
                w.spawn((at(0.0, 3.5), walker(false), body));
            }
            Scene::Masks => {
                let volume = Collider::new(Shape::Capsule {
                    radius: 0.5,
                    half_height: 0.5,
                })
                .on(VOLUMES)
                .touches(LANTERNS);
                w.spawn((at(-1.5, y), walker(false), Body { on: 0 }, volume));
                w.spawn((at(1.5, y), walker(false), body));
                let lantern = Collider::sensor(Shape::Sphere { radius: 1.0 })
                    .on(LANTERNS)
                    .touches(VOLUMES);
                w.spawn((at(-1.5, 1.0), lantern));
            }
            Scene::Kept => {
                let [a, b, c, d] =
                    [-6.0, -2.0, 2.0, 6.0].map(|x| w.spawn((at(x, y), walker(true), body)));
                w.insert(
                    a,
                    Extent {
                        half: Vec3::new(0.5, 1.0, 0.5),
                    },
                );
                w.insert(
                    b,
                    Extent {
                        half: Vec3::splat(0.1),
                    },
                );
                let _ = c;
                w.insert(d, Collider::new(Shape::Sphere { radius: 0.1 }).on(VOLUMES));
            }
            _ => {
                let first = w.spawn((at(-1.5, y), walker(plane), body));
                let second = w.spawn((at(1.5, y), walker(plane), body));
                if *scene == Scene::Volumes {
                    for who in [first, second] {
                        w.require_mut::<Character>(who).touches = WALKERS;
                    }
                }
                let balls: &[Entity] = match scene {
                    Scene::Volume => &[second],
                    Scene::Volumes => &[first, second],
                    _ => &[],
                };
                for &who in balls {
                    let ball = Collider::new(Shape::Sphere { radius: 0.1 }).on(VOLUMES);
                    w.insert(who, ball);
                }
            }
        }
    }
    fn tick(w: &mut World, _: &Input, scene: &Scene) {
        if *scene != Scene::Volumes {
            return;
        }
        if w.tick().0 == 3 {
            w.insert(
                e(1),
                Body {
                    on: WALKERS | LANTERNS,
                },
            );
        }
        walk(w, e(0), Vec3::new(0.1, 0.0, 0.0));
        walk(w, e(1), Vec3::new(-0.1, 0.0, 0.0));
    }
}

fn e(index: u32) -> Entity {
    let index = index + 1;
    Entity {
        index,
        generation: 0,
    }
}

fn x(w: &World, who: Entity) -> Vec3 {
    w.require::<Transform>(who).0.translation
}

/// The two walk toward each other, a tenth a tick for 40 ticks: far enough to
/// pass through each other twice over. They stop apart by their two radii, and
/// neither crosses the other.
fn meet(scene: Scene, seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Bodies>(scene, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    let fall = match scene {
        Scene::Plane | Scene::Volumes => 0.0,
        _ => -0.1,
    };
    let (a, b) = sim.edit(|w| {
        for _ in 0..40 {
            walk(w, e(0), Vec3::new(0.1, fall, 0.0));
            walk(w, e(1), Vec3::new(-0.1, fall, 0.0));
        }
        (x(w, e(0)), x(w, e(1)))
    });
    let apart = b.x - a.x;
    ensure!(
        (1.0 - 1e-3..=1.1).contains(&apart),
        "{scene:?}: walking into each other they stopped {apart} apart, at {a:?} and {b:?}"
    );
    Ok(())
}

#[test]
fn two_characters_walking_into_each_other_stop() {
    for scene in [Scene::Meet, Scene::Plane, Scene::Volume, Scene::Volumes] {
        meet(scene, &[]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_bodies_with_volumes_unread_are_refused() {
    refused(meet(Scene::Volumes, &[Seed::VolumesUnread]), "stopped");
}

const SCRIPT: u64 = 20;

fn hashes(sim: &mut Sim, ticks: u64) -> Vec<u64> {
    (0..ticks)
        .map(|_| {
            sim.step(1);
            sim.hash()
        })
        .collect()
}

/// The `Volumes` script, 20 ticks: the two meet at tick 10. A run loaded from
/// a save after each tick continues to the hashes of the run it was saved from.
fn loads(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Bodies>(Scene::Volumes, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    let whole = hashes(&mut sim, SCRIPT);
    let (a, b) = sim.edit(|w| (x(w, e(0)), x(w, e(1))));
    ensure!(
        (1.0 - 1e-3..=1.1).contains(&(b.x - a.x)),
        "the script's two stopped at {a:?} and {b:?}"
    );
    for at in 0..SCRIPT {
        let mut run = Sim::new::<Bodies>(Scene::Volumes, 1, Identity::default()).map_err(text)?;
        inject(&mut run, seeds, &[]);
        run.step(at);
        let mut loaded = Sim::load::<Bodies>(&run.save()).map_err(text)?;
        inject(&mut loaded, seeds, &[]);
        let rest = hashes(&mut loaded, SCRIPT - at);
        let off = rest
            .iter()
            .zip(&whole[at as usize..])
            .position(|(x, y)| x != y);
        ensure!(
            off.is_none(),
            "a run loaded at tick {at} first differs at tick {}",
            at + off.unwrap_or(0) as u64 + 1
        );
    }
    Ok(())
}

#[test]
fn a_run_loaded_at_any_tick_of_the_bodies_script_continues_alike() {
    loads(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_load_that_reads_no_body_with_a_volume_is_refused() {
    refused(loads(&[Seed::VolumesUnread]), "first differs");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_characters_capsule_ignored_is_refused() {
    for scene in [Scene::Meet, Scene::Plane, Scene::Volume] {
        refused(meet(scene, &[Seed::BodiesIgnored]), "stopped");
    }
}

/// The upper one falls onto the lower one's head and stands on it; the lower
/// one walks a fifth of its radius aside and the upper one stays where it
/// stood: a body that moves does not carry what stands on it.
fn head(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Bodies>(Scene::Head, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    sim.edit(|w| {
        let mut last = None;
        for _ in 0..30 {
            last = Some(walk(w, e(1), Vec3::new(0.0, -0.1, 0.0)));
        }
        let stood = last.expect("walked");
        let top = x(w, e(1));
        ensure!(
            stood.grounded && stood.ground == Some(e(0)) && (top.y - 3.02).abs() < 0.02,
            "falling onto the other's head it stood {stood:?} at {top:?}"
        );
        walk(w, e(0), Vec3::new(0.1, -0.1, 0.0));
        let after = walk(w, e(1), Vec3::new(0.0, -0.1, 0.0));
        let moved = x(w, e(1)) - top;
        ensure!(
            moved.x == 0.0 && after.ground == Some(e(0)),
            "the one beneath moved; the one on its head moved by {moved:?} and stands {after:?}"
        );
        Ok(())
    })
}

#[test]
fn one_on_anothers_head_stands_and_is_not_carried() {
    head(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_head_that_is_not_there_is_refused() {
    refused(head(&[Seed::BodiesIgnored]), "falling onto");
}

/// The first character's body is on no layer: the second walks through it.
/// Its contact volume still pairs with the lantern.
fn masks(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Bodies>(Scene::Masks, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    sim.edit(|w| {
        let heard: Vec<Contact> = touching::update(w).iter().copied().collect();
        let lantern = Entity {
            index: 3,
            generation: 0,
        };
        ensure!(
            heard == [Contact::new(e(0), lantern, Phase::Began)],
            "a character that blocks nothing heard {heard:?} from its lantern"
        );
        for _ in 0..40 {
            walk(w, e(1), Vec3::new(-0.1, -0.1, 0.0));
        }
        let through = x(w, e(1));
        ensure!(
            through.x < -2.4,
            "walking into a character whose body is on no layer it stopped at {through:?}"
        );
        Ok(())
    })
}

#[test]
fn a_character_that_blocks_nothing_still_triggers() {
    masks(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_bodies_that_block_whatever_their_layers_are_refused() {
    refused(masks(&[Seed::BodyLayersIgnored]), "on no layer");
}

/// The two walk toward each other at different speeds, so the one that walks
/// first in the tick they meet takes the last of the gap: given last to
/// `walk_each`, the first by entity still walks first, as two `walk`s in entity
/// order do.
fn each(seeds: &[Seed]) -> Check {
    let (m0, m1) = (Vec3::new(0.17, -0.1, 0.0), Vec3::new(-0.1, -0.1, 0.0));
    let mut sim = Sim::new::<Bodies>(Scene::Meet, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    let (given, first, n) = sim.edit(|w| {
        let (mut walked, mut first) = (Vec::new(), e(1));
        for _ in 0..12 {
            let mut moves = [(e(1), m1), (e(0), m0)];
            walk_each(w, &mut moves, &mut walked);
            first = moves[0].0;
        }
        ((x(w, e(0)), x(w, e(1))), first, walked.len())
    });
    let mut sim = Sim::new::<Bodies>(Scene::Meet, 1, Identity::default()).map_err(text)?;
    let ordered = sim.edit(|w| {
        for _ in 0..12 {
            walk(w, e(0), m0);
            walk(w, e(1), m1);
        }
        (x(w, e(0)), x(w, e(1)))
    });
    ensure!(
        given == ordered && first == e(0) && n == 2,
        "given last, the first by entity ended at {given:?}, not {ordered:?} as walked in \
         entity order"
    );
    Ok(())
}

#[test]
fn walk_each_walks_in_entity_order() {
    each(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_walks_in_the_order_given_are_refused() {
    refused(each(&[Seed::EachAsGiven]), "as walked in entity order");
}

/// How a walk is asked for: `walk`, `walk_each` and `walk_among`.
const WALKS: [&str; 3] = ["walk", "walk_each", "walk_among"];

/// The first walks into the second by `how`, a tenth a tick for 40 ticks, and
/// stops apart by their two radii.
fn blocked(sim: &mut Sim, when: &str, how: &str) -> Check {
    let (a, b) = sim.edit(|w| {
        let by = Vec3::new(0.1, 0.0, 0.0);
        for _ in 0..40 {
            match how {
                "walk_each" => walk_each(w, &mut [(e(0), by)], &mut Vec::new()),
                "walk_among" => {
                    walk_among(w, e(0), by, &[]);
                }
                _ => {
                    walk(w, e(0), by);
                }
            }
        }
        (x(w, e(0)), x(w, e(1)))
    });
    ensure!(
        (1.0 - 1e-3..=1.1).contains(&(b.x - a.x)),
        "{when}: walking into the other by `{how}` it stopped at {a:?}, the other at {b:?}"
    );
    Ok(())
}

/// Walks after a checkpoint, then goes back to it and walks again by each way
/// of asking: blocked every time.
fn walked_twice(sim: &mut Sim, when: &str) -> Check {
    sim.hold_confirmation();
    let mark = sim.checkpoint();
    blocked(sim, when, "walk")?;
    for how in WALKS {
        sim.restore(&mark).map_err(text)?;
        blocked(sim, &format!("{when}, after a rollback"), how)?;
    }
    Ok(())
}

/// The plane's two, where no trigger update ever runs: a rollback to before
/// the first walk, in the run, in a run loaded before it and in a fork made
/// before it, walks into a body as the first walk did.
fn rolled_before_any_update(seeds: &[Seed]) -> Check {
    let started = || -> Result<Sim, String> {
        let mut sim = Sim::new::<Bodies>(Scene::Plane, 1, Identity::default()).map_err(text)?;
        inject(&mut sim, seeds, &[]);
        Ok(sim)
    };
    walked_twice(&mut started()?, "in the run")?;
    let mut loaded = Sim::load::<Bodies>(&started()?.save()).map_err(text)?;
    inject(&mut loaded, seeds, &[]);
    walked_twice(&mut loaded, "in a run loaded")?;
    let budget = ForkBudget {
        ticks: 20,
        bytes: 1 << 20,
    };
    let mut fork = started()?.fork(budget).map_err(text)?;
    walked_twice(&mut fork, "in a fork")
}

#[test]
fn a_rollback_before_any_trigger_update_still_meets_the_bodies() {
    rolled_before_any_update(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_restore_that_keeps_the_bodies_last_read_is_refused() {
    refused(
        rolled_before_any_update(&[Seed::RestoreKeepsBodies]),
        "in the run, after a rollback",
    );
}

/// Each of the `Kept` four walks nowhere; then a search by mask finds the
/// body with a collider by its collider's layer and no other, and a search
/// for every entity finds all four, each colliderless one on no layer with a
/// box of its body's size.
fn layered(sim: &mut Sim, when: &str) -> Check {
    let (bodies, volumes, all, kept) = sim.edit(|w| {
        for i in 0..4 {
            walk(w, e(i), Vec3::ZERO);
        }
        let (lo, hi) = (Vec3::new(-10.0, -5.0, -5.0), Vec3::new(10.0, 5.0, 5.0));
        let found = {
            let view = spatial::of(w);
            let found = |f| view.in_box(lo, hi, f);
            (
                found(Filter::layers(WALKERS)),
                found(Filter::layers(VOLUMES)),
                found(Filter::ALL),
            )
        };
        let kept: Vec<_> = (0..3)
            .map(|i| {
                (
                    w.get::<Extent>(e(i)).map(|x| x.half),
                    w.get::<Layers>(e(i)).map(|l| *l),
                )
            })
            .collect();
        (found.0, found.1, found.2, kept)
    });
    let half = Some(Vec3::new(0.5, 1.0, 0.5));
    ensure!(
        bodies.is_empty()
            && volumes == [e(3)]
            && all == [e(0), e(1), e(2), e(3)]
            && kept.iter().all(|k| *k == (half, Some(Layers(0)))),
        "{when}: by the bodies' layer a search found {bodies:?}, by the ball's {volumes:?}, \
         and of every entity {all:?}; the colliderless ones' boxes and layers are {kept:?}"
    );
    Ok(())
}

/// The `Kept` four, live, after a rollback to before their first walk, in a
/// run loaded before it and in a fork made before it.
fn kept_boxes(seeds: &[Seed]) -> Check {
    let started = || -> Result<Sim, String> {
        let mut sim = Sim::new::<Bodies>(Scene::Kept, 1, Identity::default()).map_err(text)?;
        inject(&mut sim, seeds, &[]);
        Ok(sim)
    };
    let mut sim = started()?;
    sim.hold_confirmation();
    let mark = sim.checkpoint();
    layered(&mut sim, "in the run")?;
    sim.restore(&mark).map_err(text)?;
    layered(&mut sim, "after a rollback")?;
    let mut loaded = Sim::load::<Bodies>(&started()?.save()).map_err(text)?;
    inject(&mut loaded, seeds, &[]);
    layered(&mut loaded, "in a run loaded")?;
    let budget = ForkBudget {
        ticks: 20,
        bytes: 1 << 20,
    };
    layered(&mut started()?.fork(budget).map_err(text)?, "in a fork")
}

#[test]
fn a_body_given_a_box_of_its_size_is_still_on_no_layer() {
    kept_boxes(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_layers_written_only_with_the_box_are_refused() {
    refused(kept_boxes(&[Seed::LayersWithBox]), "by the bodies' layer");
}
