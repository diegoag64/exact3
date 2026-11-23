//! Check 2: in random worlds of 2,000 colliders (turned, scaled, offset, some
//! under a parent, some sensors, on three layers), every query form answers what
//! testing every collider answers, in the stated order, with the layers, the
//! excluded entity and sensors honoured; and each batch answers as its requests
//! alone.

#[cfg(debug_assertions)]
use super::refused;
use super::{collider, entities, registration, Check, Rng};
use exact_game_collide::{
    self as collide, overlaps, ray, sweep, Cast, Collider, Filter, Hit, Placed, Probe, Ray, Seed,
    Shape,
};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;

pub struct Scattered;

/// How many colliders a world has, and the seed it is drawn from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Drawn {
    pub colliders: u32,
    pub seed: u64,
}

impl Game for Scattered {
    type Args = Drawn;
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, d: &Drawn) {
        let mut rng = Rng(d.seed);
        let carriers: Vec<Entity> = (0..20)
            .map(|_| {
                let mut pose = rng.pose(Vec3::ZERO, 10.0, false);
                pose.scale = Vec3::splat(rng.f(0.7, 1.4));
                w.spawn((Transform(pose),))
            })
            .collect();
        for _ in 0..d.colliders {
            let c = collider(&mut rng, 1.0);
            let boxed = matches!(c.shape, Shape::Box { .. });
            let under = rng.chance(0.1).then(|| carriers[rng.below(20) as usize]);
            let spread = if under.is_some() { 3.0 } else { 12.0 };
            let e = w.spawn((Transform(rng.pose(Vec3::ZERO, spread, boxed)), c));
            if let Some(parent) = under {
                w.set_parent(e, Some(parent)).expect("a carrier");
            }
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Drawn) {}
}

/// What a filter says, so a scan can say it too.
#[derive(Clone, Copy, Debug)]
pub struct Said {
    pub layers: u32,
    pub except: Option<Entity>,
    pub sensors: bool,
}

impl Said {
    pub fn filter(&self) -> Filter {
        let f = Filter::layers(self.layers);
        let f = self.except.map_or(f, |e| f.except(e));
        if self.sensors {
            f.sensors()
        } else {
            f
        }
    }
    fn takes(&self, e: Entity, c: &Collider, sensors: bool) -> bool {
        c.on & self.layers != 0 && Some(e) != self.except && (sensors || self.sensors || !c.sensor)
    }
}

/// Every collider of the world, placed at its world pose.
pub fn every(w: &World) -> Vec<(Entity, Collider, Placed)> {
    let mut out = Vec::new();
    w.query::<(&Collider, &WorldPose)>()
        .for_each_entity(|e, (c, p)| {
            out.push((
                e,
                *c,
                Placed::new(&c.shape, c.offset, &p.0).expect("placed"),
            ));
        });
    out
}

fn hit(entity: Entity, t: collide::Touch) -> Hit {
    Hit::of(entity, &t)
}

fn sorted(mut hits: Vec<Hit>) -> Vec<Hit> {
    hits.sort_by(|a, b| {
        a.distance
            .total_cmp(&b.distance)
            .then(a.entity.cmp(&b.entity))
    });
    hits
}

pub fn scan_ray(all: &[(Entity, Collider, Placed)], q: &Ray, said: &Said) -> Vec<Hit> {
    sorted(
        all.iter()
            .filter(|(e, c, _)| said.takes(*e, c, false))
            .filter_map(|(e, _, p)| ray(q.origin, q.direction, q.max, p).map(|t| hit(*e, t)))
            .collect(),
    )
}

pub fn scan_overlap(all: &[(Entity, Collider, Placed)], q: &Probe, said: &Said) -> Vec<Entity> {
    let shape = Placed::new(&q.shape, Vec3::ZERO, &q.pose).unwrap();
    all.iter()
        .filter(|(e, c, p)| said.takes(*e, c, true) && overlaps(&shape, p))
        .map(|(e, ..)| *e)
        .collect()
}

pub fn scan_sweep(all: &[(Entity, Collider, Placed)], q: &Cast, said: &Said) -> Vec<Hit> {
    let shape = Placed::new(&q.shape, Vec3::ZERO, &q.pose).unwrap();
    sorted(
        all.iter()
            .filter(|(e, c, _)| said.takes(*e, c, false))
            .filter_map(|(e, _, p)| sweep(&shape, q.motion, p).map(|t| hit(*e, t)))
            .collect(),
    )
}

pub fn said(rng: &mut Rng, all: &[(Entity, Collider, Placed)]) -> Said {
    Said {
        layers: match rng.below(3) {
            0 => u32::MAX,
            _ => (rng.bits() as u32) & 0b111 | 1 << rng.below(3),
        },
        except: rng
            .chance(0.3)
            .then(|| all[rng.below(all.len() as u64) as usize].0),
        sensors: rng.chance(0.3),
    }
}

/// A place near a collider, so most requests find something.
fn near(rng: &mut Rng, all: &[(Entity, Collider, Placed)], w: &World) -> Vec3 {
    let e = all[rng.below(all.len() as u64) as usize].0;
    w.require::<WorldPose>(e).0.translation + rng.v(-3.0, 3.0)
}

fn worlds(seed: u64, seeds: &[Seed]) -> Check {
    let d = Drawn {
        colliders: 2_000,
        seed,
    };
    let mut sim = Sim::new::<Scattered>(d, 3, Identity::default()).map_err(|e| format!("{e:?}"))?;
    #[cfg(debug_assertions)]
    sim.edit(|w| seeds.iter().for_each(|s| collide::inject(w, *s)));
    #[cfg(not(debug_assertions))]
    let _ = seeds;
    sim.step(1);
    sim.edit(|w| {
        let all = every(w);
        let mut rng = Rng(seed ^ 0xfeed);
        let (mut rays, mut probes, mut casts, mut saids) = (vec![], vec![], vec![], vec![]);
        for _ in 0..200 {
            let s = said(&mut rng, &all);
            saids.push(s);
            let origin = near(&mut rng, &all, w);
            rays.push(Ray {
                origin,
                direction: rng.v(-1.0, 1.0),
                max: rng.f(0.0, 40.0),
                filter: s.filter(),
            });
            let kind = rng.below(3);
            let shape = rng.shape(kind, 1.5);
            let center = near(&mut rng, &all, w);
            let pose = rng.pose(center, 0.0, kind == 2);
            probes.push(Probe {
                shape,
                pose,
                filter: s.filter(),
            });
            casts.push(Cast {
                shape,
                pose,
                motion: rng.v(-8.0, 8.0),
                filter: s.filter(),
            });
        }
        let view = collide::of(w);
        let mut found = 0;
        for i in 0..200 {
            let s = &saids[i];
            let want = scan_ray(&all, &rays[i], s);
            found += want.len();
            ensure!(
                view.raycast_all(&rays[i]) == want,
                "raycast_all {:?} answers {:?}, not what a scan answers, {want:?}",
                rays[i],
                view.raycast_all(&rays[i])
            );
            ensure!(
                view.raycast(&rays[i]) == want.first().copied(),
                "raycast {:?} is not a scan's first",
                rays[i]
            );
            let want = scan_overlap(&all, &probes[i], s);
            found += want.len();
            ensure!(
                entities(view.overlap(&probes[i])) == want,
                "overlap {:?} answers {:?}, not what a scan answers, {want:?}",
                probes[i],
                view.overlap(&probes[i])
            );
            let want = scan_sweep(&all, &casts[i], s);
            found += want.len();
            ensure!(
                view.sweep_all(&casts[i]) == want,
                "sweep_all {:?} answers {:?}, not what a scan answers, {want:?}",
                casts[i],
                view.sweep_all(&casts[i])
            );
            ensure!(
                view.sweep(&casts[i]) == want.first().copied(),
                "sweep {:?} is not a scan's first",
                casts[i]
            );
            let e = all[i * 7 % all.len()].0;
            let me = all.iter().find(|x| x.0 == e).unwrap().2.clone();
            let want: Vec<Entity> = all
                .iter()
                .filter(|(x, c, p)| *x != e && s.takes(*x, c, true) && overlaps(&me, p))
                .map(|(x, ..)| *x)
                .collect();
            let filter = Said {
                except: Some(e),
                ..*s
            }
            .filter();
            ensure!(
                entities(view.overlapping(e, filter)) == want,
                "overlapping {e} answers {:?}, not what a scan answers, {want:?}",
                view.overlapping(e, filter)
            );
        }
        ensure!(found > 2_000, "the requests found only {found} colliders");
        let n = rays.len();
        let (mut a, mut b) = (vec![Vec::new(); n], vec![None; n]);
        view.raycast_all_each(&rays, &mut a);
        view.raycast_each(&rays, &mut b);
        for i in 0..n {
            ensure!(
                a[i] == view.raycast_all(&rays[i]) && b[i] == view.raycast(&rays[i]),
                "the batched raycast {i} is not the single one"
            );
        }
        let mut o = vec![Vec::new(); n];
        view.overlap_each(&probes, &mut o);
        for i in 0..n {
            ensure!(
                o[i] == view.overlap(&probes[i]),
                "the batched overlap {i} is not the single one"
            );
        }
        let (mut a, mut b) = (vec![Vec::new(); n], vec![None; n]);
        view.sweep_all_each(&casts, &mut a);
        view.sweep_each(&casts, &mut b);
        for i in 0..n {
            ensure!(
                a[i] == view.sweep_all(&casts[i]) && b[i] == view.sweep(&casts[i]),
                "the batched sweep {i} is not the single one"
            );
        }
        Ok(())
    })
}

#[test]
fn every_query_equals_a_scan() {
    for seed in [1, 2, 3] {
        worlds(seed, &[]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_candidates_from_an_extent_that_ignores_rotation_are_refused() {
    refused(
        worlds(1, &[Seed::ExtentIgnoresRotation]),
        "not what a scan answers",
    );
}

/// The answers to a few fixed requests: what a check compares between worlds.
pub fn survey(w: &mut World) -> Vec<u64> {
    let mut out = Vec::new();
    let view = collide::of(w);
    let bits = |out: &mut Vec<u64>, h: &Hit| {
        out.extend([h.entity.index as u64, h.entity.generation as u64]);
        out.extend([h.distance, h.normal.x, h.normal.y, h.normal.z].map(|x| x.to_bits() as u64));
    };
    for i in 0..24 {
        let at = Vec3::new(i as f32 * 2.5 - 30.0, (i % 5) as f32 * 3.0 - 6.0, 0.5);
        let ray = Ray {
            origin: at,
            direction: Vec3::new(1.0, 0.3, -0.2),
            max: 30.0,
            filter: Filter::ALL,
        };
        view.raycast_all(&ray)
            .iter()
            .for_each(|h| bits(&mut out, h));
        let pose = Pose {
            translation: at,
            ..Pose::IDENTITY
        };
        let probe = Probe {
            shape: Shape::Sphere { radius: 2.0 },
            pose,
            filter: Filter::ALL,
        };
        out.extend(view.overlap(&probe).iter().map(|o| o.entity.index as u64));
        let cast = Cast {
            shape: Shape::Box {
                half: Vec3::splat(0.5),
            },
            pose,
            motion: Vec3::new(0.0, 6.0, 3.0),
            filter: Filter::ALL.sensors(),
        };
        view.sweep_all(&cast).iter().for_each(|h| bits(&mut out, h));
        out.push(u64::MAX);
    }
    out
}
