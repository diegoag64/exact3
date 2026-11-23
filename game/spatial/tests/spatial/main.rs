//! The spatial index's acceptance check. Each check is a function returning what
//! it refused; each `seeded_` test is a failure it must refuse (LLP 1177.010 W1).
//! The index counts its work in a development build only, so a release runs the
//! counted laws against counts of zero, and every other check whole.

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        let held: bool = $cond;
        if !held {
            return Err(format!($($why)+));
        }
    };
}

mod answers;
mod batch;
mod bounds;
mod candidates;
mod crowd;
mod dense;
mod digest;
mod edges;
mod exact;
mod extremes;
mod fallback;
mod filtered;
mod history;
mod layers;
mod meter;
mod reach;
mod saves;
mod selection;
mod walks;
mod work;

use exact_game_core::math::{round, Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_spatial::{
    self as spatial, Aabb, Extent, Filter, Grid, Hit, Layers, Near, Round, Seed, Spatial,
};

type Check = Result<(), String>;

fn text<E: std::fmt::Display>(error: E) -> String {
    error.to_string()
}

#[track_caller]
fn refused(check: Check, why: &str) {
    let found = check.expect_err("the check passed a seeded failure");
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

/// Breaks the index on purpose, in a development build; a release injects none.
fn inject(sim: &mut Sim, seeds: &[Seed]) {
    #[cfg(debug_assertions)]
    sim.edit(|w| seeds.iter().for_each(|s| spatial::inject(w, *s)));
    #[cfg(not(debug_assertions))]
    let _ = (sim, seeds);
}

/// The tests' grid: cells of two units, and boxes that reach more than eight
/// cells kept in the coarse list.
pub struct Two;

impl Grid for Two {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 8;
}

pub const CELL: f32 = 2.0;

/// A deterministic source of numbers (SplitMix64).
pub struct Rng(pub u64);

impl Rng {
    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.bits() % n
    }
    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    /// A number in `[lo, hi)`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let unit = (self.bits() >> 40) as f32 / (1u64 << 24) as f32;
        lo + (hi - lo) * unit
    }
    /// A coordinate: often on a cell's boundary or a whole number, so boxes touch
    /// cells' faces and distances tie; sometimes far out; often negative.
    pub fn coordinate(&mut self, reach: f32) -> f32 {
        match self.below(10) {
            0..=2 => round(self.range(-reach, reach) / CELL) * CELL,
            3..=4 => round(self.range(-reach, reach)),
            5 => self.range(-reach, reach) * 40.0,
            _ => self.range(-reach, reach),
        }
    }
    pub fn point(&mut self, reach: f32, flat: bool) -> Vec3 {
        let z = if flat { 0.0 } else { self.coordinate(reach) };
        Vec3::new(self.coordinate(reach), self.coordinate(reach), z)
    }
    pub fn rotation(&mut self) -> Quat {
        let axis = Vec3::new(
            self.range(-1.0, 1.0),
            self.range(-1.0, 1.0),
            self.range(-1.0, 1.0),
        );
        Quat::from_axis_angle(axis.normalize_or_zero(), self.range(-3.2, 3.2))
    }
    /// A half extent of every kind the index keeps: a point, smaller than a cell,
    /// larger than one, about the coarse threshold, and far past it.
    pub fn half(&mut self) -> Vec3 {
        let size = match self.below(10) {
            0..=1 => return Vec3::ZERO,
            2..=4 => 0.9,
            5..=6 => 2.5,
            7..=8 => 5.0,
            _ => 30.0,
        };
        Vec3::new(
            self.range(0.0, size),
            self.range(0.0, size),
            self.range(0.0, size),
        )
    }
    pub fn pose(&mut self, reach: f32, flat: bool) -> Pose {
        let mut pose = Pose {
            translation: self.point(reach, flat),
            ..Pose::IDENTITY
        };
        if self.chance(40) {
            pose.rotation = self.rotation();
        }
        if self.chance(20) {
            pose.scale = Vec3::new(
                self.range(-2.0, 2.0),
                self.range(0.2, 2.0),
                self.range(0.2, 2.0),
            );
        }
        pose
    }
}

/// What the random worlds are made from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Scatter {
    pub seed: u64,
    pub entities: u32,
    /// Every entity on the plane `z = 0`.
    pub flat: bool,
}

/// A world of every kind of box the index keeps: points, small and large boxes,
/// rotated and scaled ones, parented ones whose products shear, entities on
/// layers, entities with an extent and no pose and with a pose and no extent.
pub struct Scattered;

impl Game for Scattered {
    type Args = Scatter;
    fn registration() -> Registration {
        meter::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, args: &Scatter) {
        let mut rng = Rng(args.seed);
        for _ in 0..args.entities {
            spawn_one(w, &mut rng, args.flat);
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Scatter) {}
}

/// Spawns one entity of a random kind.
pub fn spawn_one(w: &mut World, rng: &mut Rng, flat: bool) -> Entity {
    let e = w.spawn(());
    if !rng.chance(5) {
        w.insert(e, Transform(rng.pose(24.0, flat)));
    }
    if !rng.chance(5) {
        w.insert(e, Extent { half: rng.half() });
    }
    if rng.chance(30) {
        w.insert(e, Layers(rng.bits() as u32 & 0xf));
    }
    if rng.chance(15) && w.len() > 1 {
        let parent = pick(w, rng);
        if parent != e && !flat {
            let _ = w.set_parent(e, Some(parent));
        }
    }
    e
}

/// A random entity that has a transform or an extent.
pub fn pick(w: &World, rng: &mut Rng) -> Entity {
    let mut all: Vec<Entity> = w.query::<&Transform>().iter().map(|r| r.0).collect();
    all.extend(w.query::<&Extent>().iter().map(|r| r.0));
    all.sort_unstable();
    all.dedup();
    all[rng.below(all.len() as u64) as usize]
}

/// Changes a world as a tick might: moves, spawns, despawns, extents and layers
/// set and taken off, poses taken off, parents changed. Ends with the pose step.
pub fn churn(w: &mut World, rng: &mut Rng, flat: bool, changes: u32) {
    for _ in 0..changes {
        let e = pick(w, rng);
        match rng.below(12) {
            0..=4 => w.insert(e, Transform(rng.pose(24.0, flat))),
            5 => drop(w.despawn(e)),
            6 => drop(spawn_one(w, rng, flat)),
            7 => w.insert(e, Extent { half: rng.half() }),
            8 => drop(w.remove::<Extent>(e)),
            9 => w.insert(e, Layers(rng.bits() as u32 & 0xf)),
            10 => drop(w.remove::<Transform>(e)),
            _ if !flat => drop(w.set_parent(e, Some(pick(w, rng)).filter(|p| *p != e))),
            _ => drop(w.remove::<Layers>(e)),
        }
    }
    w.propagate();
}

/// A filter, and what the test made it from: the brute scans read these, not
/// the filter. A filter of every entity finds one on no layer; one by mask finds
/// those that share a bit with it.
#[derive(Clone, Copy, Debug)]
pub struct Made {
    pub filter: Filter,
    pub every: bool,
    pub layers: u32,
    pub except: Option<Entity>,
}

impl Made {
    pub const ALL: Made = Made {
        filter: Filter::ALL,
        every: true,
        layers: u32::MAX,
        except: None,
    };
}

/// A random filter: every entity, some layers or every layer by mask, and
/// sometimes one entity left out.
pub fn filter(w: &World, rng: &mut Rng) -> Made {
    let mut f = Made::ALL;
    if !rng.chance(60) {
        f.layers = match rng.chance(15) {
            true => u32::MAX,
            false => rng.bits() as u32 & 0xf,
        };
        (f.filter, f.every) = (Filter::layers(f.layers), false);
    }
    if rng.chance(25) {
        let e = pick(w, rng);
        (f.filter, f.except) = (f.filter.except(e), Some(e));
    }
    f
}

/// Every entity's box, read from the world and not from the index: the brute
/// scan the index's answers are compared with.
pub fn boxes(w: &World) -> Vec<(Entity, Aabb, u32)> {
    let mut all = Vec::new();
    type Row<'a> = (
        &'a WorldPose,
        &'a Extent,
        Option<&'a Layers>,
        Option<&'a WorldMatrix>,
    );
    w.query::<Row>()
        .for_each_entity(|e, (pose, extent, layers, matrix)| {
            let aabb = Aabb::of(&pose.0, matrix.map(|m| &m.0), extent.half);
            all.push((e, aabb, layers.map_or(u32::MAX, |l| l.0)));
        });
    all
}

pub fn passes(e: Entity, layers: u32, f: &Made) -> bool {
    (f.every || layers & f.layers != 0) && Some(e) != f.except
}

/// The brute scans' arithmetic, written here and not taken from the crate: in
/// `f64`, from the `f32` inputs, where no square of a finite `f32` overflows or
/// underflows. The extreme cases are checked again in exact integers
/// (`exact.rs`).
pub mod oracle {
    use super::*;

    pub fn wide(v: Vec3) -> [f64; 3] {
        [v.x as f64, v.y as f64, v.z as f64]
    }

    /// The squares of the distances from a point to the box's nearest point and
    /// to its farthest.
    pub fn reach(b: &Aabb, p: Vec3) -> (f64, f64) {
        let (lo, hi, p) = (wide(b.min), wide(b.max), wide(p));
        let (mut near, mut far) = (0.0, 0.0);
        for i in 0..3 {
            let gap = if p[i] < lo[i] {
                lo[i] - p[i]
            } else if p[i] > hi[i] {
                p[i] - hi[i]
            } else {
                0.0
            };
            let span = f64::max((p[i] - lo[i]).abs(), (hi[i] - p[i]).abs());
            near += gap * gap;
            far += span * span;
        }
        (near, far)
    }

    /// A direction divided by its largest component, then by its length.
    pub fn unit(d: Vec3) -> [f64; 3] {
        let d = wide(d);
        let big = d.iter().fold(0.0f64, |m, x| m.max(x.abs()));
        let s = d.map(|x| x / big);
        let length = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
        s.map(|x| x / length)
    }

    /// The slab test: where a ray enters the box within `max`, and the axis of
    /// the face it enters through.
    pub fn enter(b: &Aabb, o: Vec3, d: [f64; 3], max: f64) -> Option<(f64, Option<usize>)> {
        let (lo, hi, o) = (wide(b.min), wide(b.max), wide(o));
        let (mut t0, mut t1, mut face) = (0.0f64, max, None);
        for i in 0..3 {
            if d[i] == 0.0 {
                if o[i] < lo[i] || o[i] > hi[i] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((lo[i] - o[i]) / d[i], (hi[i] - o[i]) / d[i]);
            let (near, far) = if a <= b { (a, b) } else { (b, a) };
            if near > t0 {
                t0 = near;
                face = Some(i);
            }
            if far < t1 {
                t1 = far;
            }
            if t0 > t1 {
                return None;
            }
        }
        Some((t0, face))
    }
}

pub fn brute_within(all: &[(Entity, Aabb, u32)], c: Vec3, r: f32, f: &Made) -> Vec<Entity> {
    let r2 = r as f64 * r as f64;
    let hit = |(e, b, l): &&(Entity, Aabb, u32)| passes(*e, *l, f) && oracle::reach(b, c).0 <= r2;
    all.iter().filter(hit).map(|x| x.0).collect()
}

pub fn brute_in_box(all: &[(Entity, Aabb, u32)], q: Aabb, f: &Made) -> Vec<Entity> {
    let hit = |(e, b, l): &&(Entity, Aabb, u32)| passes(*e, *l, f) && b.intersects(&q);
    all.iter().filter(hit).map(|x| x.0).collect()
}

pub fn brute_nearest(
    all: &[(Entity, Aabb, u32)],
    p: Vec3,
    max: Option<f32>,
    k: usize,
    f: &Made,
) -> Vec<Near> {
    let max2 = max.map_or(f64::INFINITY, |m| m as f64 * m as f64);
    let mut found: Vec<(f64, Entity)> = all
        .iter()
        .filter(|(e, _, l)| passes(*e, *l, f))
        .map(|(e, b, _)| (oracle::reach(b, p).0, *e))
        .filter(|(d, _)| *d <= max2)
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.index.cmp(&b.1.index)));
    found.truncate(k);
    let near = |(d, e): (f64, Entity)| Near {
        entity: e,
        distance: d.sqrt() as f32,
    };
    found.into_iter().map(near).collect()
}

/// The candidates of a nearest request: each box within `max` no farther than
/// the `k`th least distance to the farthest point of a box within `max`.
pub fn brute_nearest_candidates(
    all: &[(Entity, Aabb, u32)],
    p: Vec3,
    max: Option<f32>,
    k: usize,
    f: &Made,
) -> Vec<Entity> {
    let max2 = max.map_or(f64::INFINITY, |m| m as f64 * m as f64);
    let within: Vec<(Entity, f64, f64)> = all
        .iter()
        .filter(|(e, _, l)| passes(*e, *l, f))
        .map(|(e, b, _)| (*e, oracle::reach(b, p)))
        .filter(|(_, (near, _))| *near <= max2)
        .map(|(e, (near, far))| (e, near, far))
        .collect();
    let mut far: Vec<f64> = within.iter().map(|x| x.2).collect();
    far.sort_by(f64::total_cmp);
    let kth = if k == 0 {
        -1.0
    } else {
        far.get(k - 1).copied().unwrap_or(f64::INFINITY)
    };
    within.iter().filter(|x| x.1 <= kth).map(|x| x.0).collect()
}

pub fn brute_ray(
    all: &[(Entity, Aabb, u32)],
    o: Vec3,
    d: Vec3,
    max: Option<f32>,
    f: &Made,
) -> Vec<Hit> {
    let (u, max) = (oracle::unit(d), max.map_or(f64::INFINITY, |m| m as f64));
    let mut hits: Vec<(f64, Entity, Option<usize>)> = Vec::new();
    for (e, b, l) in all {
        if let Some((t, face)) = oracle::enter(b, o, u, max).filter(|_| passes(*e, *l, f)) {
            hits.push((t, *e, face));
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.index.cmp(&b.1.index)));
    let o64 = oracle::wide(o);
    let hit = |(t, e, face): (f64, Entity, Option<usize>)| {
        let at = [0, 1, 2].map(|i| (o64[i] + u[i] * t) as f32);
        let normal = face.map_or(Vec3::ZERO, |i| {
            [Vec3::X, Vec3::Y, Vec3::Z][i] * if u[i] > 0.0 { -1.0 } else { 1.0 }
        });
        Hit {
            entity: e,
            distance: t as f32,
            point: Vec3::new(at[0], at[1], at[2]),
            normal,
        }
    };
    hits.into_iter().map(hit).collect()
}

/// Whether two answers are the same, bit for bit.
pub fn same_near(a: &[Near], b: &[Near]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.entity == y.entity && x.distance.to_bits() == y.distance.to_bits())
}

pub fn same_hits(a: &[Hit], b: &[Hit]) -> bool {
    let bits = |v: Vec3| [v.x, v.y, v.z].map(f32::to_bits);
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.entity == y.entity
                && x.distance.to_bits() == y.distance.to_bits()
                && bits(x.point) == bits(y.point)
                && bits(x.normal) == bits(y.normal)
        })
}

/// The proof, as a check.
pub fn proven(w: &mut World, when: &str) -> Check {
    ensure!(
        spatial::Spatial::rebuilt_equals(w),
        "the kept index is not the one rebuilt from the world {when}"
    );
    Ok(())
}

/// What a check that should panic said, or that it did not.
pub fn panics(ask: impl FnOnce()) -> Option<String> {
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(ask)).err()?;
    let text = caught
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| caught.downcast_ref::<&str>().map(|s| s.to_string()));
    Some(text.unwrap_or_default())
}
