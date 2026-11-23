//! Check 6 at the skin and far from the origin: the gap a character keeps from a
//! wall along its normal holds for motions from a thousandth of its radius to ten
//! radii, head on to a tenth of a degree; and a position is checked as it is
//! stored, so a walk a million and ten million from the origin leaves it inside
//! nothing.
//!
//! The character is radius 0.5, height 2, skin 0.01. A gap is compared within
//! `GAP`, 2^-16 of the radius: the sweep stops within 2^-32 of its scale and a
//! position near 3 rounds by 2.4e-7. A walk states a wider bound (what it passes
//! within the skin of at a closing under 2^-20 comes nearer by up to 2^-20 of
//! the motion a slide, until a 64th of the skin, when it moves back out); these
//! approaches stop at the skin and slide along it, and stay within `GAP`.

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, registration, text, Check, Few};
use exact_game_collide::{overlaps, Collider, Placed, Shape};
use exact_game_core::math::{self, Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{walk, Character, Seed, Walked};

const RADIUS: f32 = 0.5;
const SKIN: f32 = 0.01;
const DEG: f32 = core::f32::consts::PI / 180.0;
const GAP: f32 = 0.5 / 65_536.0;

/// Where a world is from the origin, and which: a wall met head on, the same
/// wall turned 30 degrees about up, or a 30 degree ramp walked up; and the wall
/// alone at the origin, for the skin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Place {
    pub at: f32,
    pub case: u32,
}

const HEAD_ON: u32 = 0;
const SLANT: u32 = 1;
const RAMP: u32 = 2;
const SKIN_WALL: u32 = 3;

pub struct Far;

fn solid(w: &mut World, half: Vec3, at: Vec3, rotation: Quat) -> Entity {
    let pose = Pose {
        translation: at,
        rotation,
        ..Pose::IDENTITY
    };
    w.spawn((Transform(pose), Collider::new(Shape::Box { half })))
}

/// The wall's centre's offset from the character and its half extent along
/// `x`: at a million, the review's case, whose advance of 0.48 rounds to a
/// position a hundredth inside; at ten million, one whose advance of 0.69 rounds
/// to a whole unit, 0.3 inside.
fn wall(at: f32) -> (f32, f32) {
    match at >= 5.0e6 {
        true => (3.0, 1.8),
        false => (2.0, 1.01),
    }
}

impl Game for Far {
    type Args = Place;
    fn registration() -> Registration {
        registration::<Few>()
    }
    fn setup(w: &mut World, p: &Place) {
        let (offset, half) = wall(p.at);
        let start = match p.case {
            HEAD_ON | SLANT => {
                let turn = match p.case {
                    SLANT => Quat::from_axis_angle(Vec3::Y, 30.0 * DEG),
                    _ => Quat::IDENTITY,
                };
                let centre = Vec3::new(p.at + offset, 0.0, 0.0);
                solid(w, Vec3::new(half, 10.0, 10.0), centre, turn);
                Vec3::new(p.at, 0.0, 0.0)
            }
            RAMP => {
                let (s, c) = math::sin_cos(30.0 * DEG);
                let (along, up) = (Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0));
                let foot = Vec3::new(p.at, 0.0, 0.0);
                let turn = Quat::from_axis_angle(Vec3::Z, 30.0 * DEG);
                solid(
                    w,
                    Vec3::new(10.0, 1.0, 10.0),
                    foot + along * 10.0 - up,
                    turn,
                );
                Vec3::new(p.at + 1.0, 2.5, 0.0)
            }
            _ => {
                solid(
                    w,
                    Vec3::new(0.5, 3.0, 40.0),
                    Vec3::new(3.5, 0.0, 0.0),
                    Quat::IDENTITY,
                );
                Vec3::ZERO
            }
        };
        let pose = Pose {
            translation: start,
            ..Pose::IDENTITY
        };
        w.spawn((Transform(pose), Character::new(RADIUS, 2.0)));
    }
    fn tick(_: &mut World, _: &Input, _: &Place) {}
}

fn character(w: &World) -> Entity {
    w.query::<&Character>()
        .iter()
        .map(|r| r.0)
        .last()
        .expect("a character")
}

/// The character's capsule where it is.
fn capsule(at: Vec3) -> Placed {
    let shape = Shape::Capsule {
        radius: RADIUS,
        half_height: 1.0 - RADIUS,
    };
    let pose = Pose {
        translation: at,
        ..Pose::IDENTITY
    };
    Placed::new(&shape, Vec3::ZERO, &pose).expect("a capsule")
}

/// The positions after each walk, the first where it starts, and what each
/// walk said; the character moved to `from` first, if given.
fn run(
    place: Place,
    from: Option<Vec3>,
    motion: Vec3,
    ticks: usize,
    seeds: &[Seed],
) -> Result<(Vec<Vec3>, Vec<Walked>), String> {
    let mut sim = Sim::new::<Far>(place, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    let first = sim.edit(|w| {
        let e = character(w);
        if let Some(at) = from {
            w.require_mut::<Transform>(e).0.translation = at;
        }
        w.require::<Transform>(e).0.translation
    });
    let (mut at, mut walked) = (vec![first], Vec::new());
    for _ in 0..ticks {
        let (w, p) = sim.edit(|w| {
            let e = character(w);
            let walked = walk(w, e, motion);
            (walked, w.require::<Transform>(e).0.translation)
        });
        at.push(p);
        walked.push(w);
    }
    Ok((at, walked))
}

/// Each world's solids, placed: the first entities of the world.
fn solids(place: Place) -> Result<Vec<Placed>, String> {
    let mut sim = Sim::new::<Far>(place, 1, Identity::default()).map_err(text)?;
    Ok(sim.edit(|w| {
        w.propagate();
        let mut out = Vec::new();
        w.query::<(&Collider, &WorldPose)>()
            .for_each_entity(|_, (c, p)| out.push(Placed::new(&c.shape, c.offset, &p.0)));
        out.into_iter().map(|p| p.expect("a solid")).collect()
    }))
}

/// A million and ten million from the origin, head on, at a slant and up a
/// ramp: after every walk the capsule as stored overlaps nothing, and the walk
/// says it is inside nothing.
fn far(seeds: &[Seed]) -> Check {
    for at in [1.0e6f32, 1.0e7] {
        for (case, what, motion) in [
            (HEAD_ON, "head on", Vec3::X),
            (SLANT, "at a slant", Vec3::X),
            (RAMP, "up a ramp", Vec3::new(0.6, -0.3, 0.0)),
        ] {
            let place = Place { at, case };
            let (positions, walked) = run(place, None, motion, 30, seeds)?;
            let solids = solids(place)?;
            for (t, (p, w)) in positions[1..].iter().zip(&walked).enumerate() {
                let inside = solids.iter().any(|s| overlaps(&capsule(*p), s));
                ensure!(
                    !inside && w.inside.is_none(),
                    "{at:e} from the origin, {what}, after walk {t} the capsule at {p:?} \
                     overlaps a solid: {inside}, and the walk says it is inside {:?}",
                    w.inside
                );
            }
            if at == 1.0e6 && case == HEAD_ON {
                ensure!(
                    positions[30].x > positions[0].x,
                    "a million from the origin, head on, it never moved: {:?}",
                    positions[30]
                );
            }
        }
    }
    Ok(())
}

#[test]
fn far_from_the_origin_a_walk_leaves_it_inside_nothing() {
    far(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_walk_that_stores_a_position_unchecked_is_refused() {
    refused(far(&[Seed::Unrounded]), "1e6 from the origin, head on");
}

/// The gap along the wall's normal (its face is at `x = 3`) after each walk at
/// `angle` to the face by `length` a tick, from `start` away: never under the
/// skin by more than `GAP`, and at the end within one tick's approach (or an
/// eighth of the skin, the least move toward a surface) of it. The least gap is
/// returned.
fn approach(
    length: f32,
    angle: f32,
    start: f32,
    ticks: usize,
    seeds: &[Seed],
) -> Result<f32, String> {
    let (s, c) = math::sin_cos(angle * DEG);
    let motion = Vec3::new(s, 0.0, c) * length;
    let from = Vec3::new(3.0 - RADIUS - start, 0.0, -35.0);
    let place = Place {
        at: 0.0,
        case: SKIN_WALL,
    };
    let (positions, _) = run(place, Some(from), motion, ticks, seeds)?;
    let gaps: Vec<f32> = positions.iter().map(|p| 3.0 - (p.x + RADIUS)).collect();
    let least = gaps.iter().copied().fold(f32::MAX, f32::min);
    let near = SKIN + (length * s).max(SKIN / 8.0) + GAP;
    ensure!(
        least >= SKIN - GAP,
        "walked at {angle} degrees by {length} a tick from {start}, its gap along the normal \
         came to {least}, under the skin, {SKIN}, by more than {GAP}"
    );
    ensure!(
        gaps[ticks] <= near,
        "walked at {angle} degrees by {length} a tick from {start}, it ended {} from the \
         wall, not within {near}",
        gaps[ticks]
    );
    Ok(least)
}

fn skin(seeds: &[Seed]) -> Check {
    // The review's case: 0.02 from the wall, a hundredth a tick at one degree.
    let least = approach(0.01, 1.0, 0.02, 600, seeds)?;
    println!("0.02 away, 0.01 a tick at 1 degree: the least gap is {least}");
    let mut lowest = f32::MAX;
    for length in [0.0005f32, 0.001, 0.01, 0.1, 1.0, 5.0] {
        for angle in [90.0f32, 30.0, 3.0, 1.0, 0.3, 0.1] {
            let closing = length * math::sin(angle * DEG);
            let start = SKIN + (4.0 * closing).min(0.02);
            let reach = ((start - SKIN) / closing).ceil() as usize + 20;
            let along = 70.0 / (length * math::cos(angle * DEG)).max(1e-6);
            let ticks = reach.min(along as usize).max(4);
            lowest = lowest.min(approach(length, angle, start, ticks, seeds)?);
        }
    }
    println!("from a thousandth of the radius to ten radii a tick, head on to 0.1 degrees: the least gap is {lowest}");
    Ok(())
}

#[test]
fn the_skin_holds_for_small_and_grazing_motions() {
    skin(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_wall_looked_for_a_fixed_distance_ahead_is_refused() {
    refused(skin(&[Seed::FixedReach]), "under the skin");
}
