//! A fixed script whose answers are digested: a swarm whose hunters chase what
//! the index finds nearest them, in their tick, and a survey of every kind of
//! query after each tick. The test pins its digest; the examples print it on
//! this machine and as wasm32 (`scripts/three-architectures`).

use exact_game_core::data::Hasher;
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_spatial::{
    self as spatial, Extent, Filter, Grid, InBox, Layers, RayRequest, Within,
};

struct Cells;

impl Grid for Cells {
    const CELL: f32 = 3.0;
    const COARSE: u32 = 16;
}

/// A number in `[lo, hi)` from a roll at an address.
fn unit(w: &World, key: u64, purpose: &str, lo: f32, hi: f32) -> f32 {
    lo + (hi - lo) * ((w.roll(key, purpose) >> 40) as f32 / 16_777_216.0)
}

fn spawn(w: &mut World, key: u64) -> Entity {
    let at = Vec3::new(
        unit(w, key, "x", -60.0, 60.0),
        unit(w, key, "y", -60.0, 60.0),
        unit(w, key, "z", -6.0, 6.0),
    );
    let turn = Quat::from_axis_angle(Vec3::Z, unit(w, key, "turn", -3.0, 3.0));
    let size = [0.0, 0.4, 2.0, 9.0][(w.roll(key, "size") % 4) as usize];
    let half = Vec3::new(size, unit(w, key, "h", 0.0, size), size * 0.5);
    let pose = Pose {
        translation: at,
        rotation: turn,
        ..Pose::IDENTITY
    };
    let e = w.spawn((Transform(pose), Extent { half }));
    if w.roll(key, "layer").is_multiple_of(3) {
        w.insert(e, Layers(1 << (w.roll(key, "which") % 3)));
    }
    e
}

struct Swarm;

impl Game for Swarm {
    type Args = ();
    fn registration() -> Registration {
        spatial::register::<Cells>(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        let all: Vec<Entity> = (0..400).map(|i| spawn(w, i)).collect();
        for (i, e) in all.iter().enumerate().skip(1).step_by(17) {
            let _ = w.set_parent(*e, Some(all[i - 1]));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let t = w.tick().0;
        let hunters: Vec<Entity> = w
            .query::<&Layers>()
            .iter()
            .filter(|(_, l)| l.0 == 1)
            .map(|r| r.0)
            .take(12)
            .collect();
        for hunter in hunters {
            let at = w.require::<WorldPose>(hunter).0.translation;
            let prey =
                spatial::of(w).nearest(at, Some(40.0), 1, Filter::layers(0b110).except(hunter));
            let Some(prey) = prey.first().map(|n| n.entity) else {
                continue;
            };
            let to = w.require::<WorldPose>(prey).0.translation;
            if w.parent(hunter).is_none() {
                w.require_mut::<Transform>(hunter).0.translation =
                    at + (to - at).normalize_or_zero() * 1.5;
                w.propagate();
            }
        }
        for j in 0..20u64 {
            let all: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
            let e = all[(w.roll(j, "mover") % all.len() as u64) as usize];
            let step = Vec3::new(
                unit(w, j, "dx", -2.0, 2.0),
                unit(w, j, "dy", -2.0, 2.0),
                0.0,
            );
            if let Some(mut pose) = w.get_mut::<Transform>(e) {
                pose.0.translation += step;
            }
        }
        if t % 4 == 1 {
            let all: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
            w.despawn(all[(w.roll(0, "gone") % all.len() as u64) as usize]);
            spawn(w, 1000 + t);
        }
    }
}

/// Folds every kind of answer about fixed places into the hash.
fn survey(w: &mut World, h: &mut Hasher) {
    let view = spatial::of(w);
    let entity = |h: &mut Hasher, e: Entity| {
        h.u64(e.index as u64);
        h.u64(e.generation as u64);
    };
    let places: Vec<Vec3> = (0..8)
        .map(|i| Vec3::new(i as f32 * 13.0 - 50.0, 30.0 - i as f32 * 9.0, 0.0))
        .collect();
    for (i, &p) in places.iter().enumerate() {
        let f = if i % 2 == 0 {
            Filter::ALL
        } else {
            Filter::layers(0b11)
        };
        view.within(p, 7.5, f)
            .into_iter()
            .for_each(|e| entity(h, e));
        view.in_box(p - Vec3::splat(6.0), p + Vec3::splat(4.5), f)
            .into_iter()
            .for_each(|e| entity(h, e));
        for n in view.nearest(p, None, 5, f) {
            entity(h, n.entity);
            h.u64(n.distance.to_bits() as u64);
        }
        let d = Vec3::new(1.0, i as f32 * 0.25 - 1.0, 0.1);
        for hit in view
            .ray(p, d, Some(90.0), f)
            .into_iter()
            .chain(view.ray_first(-p, d, Some(90.0), f))
        {
            entity(h, hit.entity);
            for x in [
                hit.distance,
                hit.point.x,
                hit.point.y,
                hit.point.z,
                hit.normal.x,
                hit.normal.y,
                hit.normal.z,
            ] {
                h.u64(x.to_bits() as u64);
            }
        }
    }
    let within: Vec<Within> = places
        .iter()
        .map(|&center| Within {
            center,
            radius: 5.0,
            filter: Filter::ALL,
        })
        .collect();
    let boxes: Vec<InBox> = places
        .iter()
        .map(|&p| InBox {
            min: p,
            max: p + Vec3::splat(8.0),
            filter: Filter::ALL,
        })
        .collect();
    let rays: Vec<RayRequest> = places
        .iter()
        .map(|&origin| RayRequest {
            origin,
            direction: Vec3::Y,
            max: Some(40.0),
            filter: Filter::ALL,
        })
        .collect();
    let (mut a, mut b, mut c) = (
        vec![Vec::new(); 8],
        vec![Vec::new(); 8],
        vec![Vec::new(); 8],
    );
    view.within_each(&within, &mut a);
    view.in_box_each(&boxes, &mut b);
    view.ray_each(&rays, &mut c);
    a.iter().chain(&b).flatten().for_each(|e| entity(h, *e));
    c.iter()
        .flatten()
        .for_each(|hit| h.u64(hit.distance.to_bits() as u64));
}

/// The digest of 60 ticks' answers and of the world's hash after them.
pub fn digest() -> u64 {
    digest_with(|_| {})
}

/// The digest, of a simulation `prepare` is given first.
pub fn digest_with(prepare: impl FnOnce(&mut Sim)) -> u64 {
    let mut sim = Sim::new::<Swarm>((), 7, Identity::default()).expect("the script's registration");
    prepare(&mut sim);
    let mut h = Hasher::new();
    for _ in 0..60 {
        sim.step(1);
        sim.edit(|w| survey(w, &mut h));
    }
    h.u64(sim.hash());
    h.finish()
}
