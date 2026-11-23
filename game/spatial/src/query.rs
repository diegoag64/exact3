//! What a tick asks the index, one request at a time or in batches.

use crate::index::{Entry, Index, Key};
use crate::search::{apart, cube, Fallback, Jobs, Walk, SLACK};
use crate::shape::{clip, finite, magnitude, root, unit, wide, Aabb, Wide};
use crate::{Filter, Seed};
use exact_game_core::math::Vec3;
use exact_game_core::{Entity, World};
use std::collections::BinaryHeap;

/// The index, brought up to the world's revision, for one tick's questions; and
/// the world, which a caller reads while it asks ([`View::reader`]).
///
/// # What a request may hold
///
/// Points, centres, origins and box corners are finite; radii are finite and at
/// least zero; a box's least corner is not past its greatest; a ray's direction is
/// finite and not zero, of any length. A greatest distance is a finite distance
/// of at least zero, or `None` for none. Anything else is refused by a panic that
/// names it and what to ask instead.
///
/// # What an answer holds
///
/// Every distance is compared in `f64` from the `f32` inputs: there the square
/// of any finite `f32` neither overflows nor underflows, the product of two is
/// exact, and addition, multiplication, division, comparison and the square
/// root give the same bits on arm64, x86-64 and wasm32. So distances that differ
/// by less than `f64` rounding compare equal, and are ordered by entity index;
/// every other comparison is the exact one. A distance or a point is returned
/// as `f32` only where it is one: a nearest entity or a hit farther than an
/// `f32` holds, which only a request with no greatest distance can find, is
/// refused by name.
///
/// # What a request costs
///
/// A request reads the coarse list whole, and the cells its request reaches
/// within the cells that hold boxes. It generates the keys of those cells only
/// while they number no more than the cells the grid holds; past that it walks
/// the cells the grid holds instead. So no request generates more keys than the
/// smaller of its own volume in cells and the cells the grid holds, or reaches
/// more than twice that many cells.
/// What a view lends cannot write a component:
/// ```compile_fail
/// use exact_game_core::*;
/// fn write(v: &exact_game_spatial::View, e: Entity) {
///     v.reader().require_mut::<Transform>(e).0 = math::Pose::IDENTITY;
/// }
/// ```
/// ```
/// use exact_game_core::*;
/// fn read(v: &exact_game_spatial::View, e: Entity) {
///     let _ = v.reader().get::<Transform>(e);
/// }
/// ```
/// It cannot spawn:
/// ```compile_fail
/// fn spawn(v: &exact_game_spatial::View) { v.reader().spawn(()); }
/// ```
/// ```
/// fn spawn(w: &mut exact_game_core::World) { w.spawn(()); }
/// ```
/// It cannot read work history:
/// ```compile_fail
/// fn history(v: &exact_game_spatial::View) { exact_game_spatial::work(v.reader()); }
/// ```
/// ```
/// use exact_game_core::{World, engine::EngineKey};
/// fn history(w: &World, key: &EngineKey) { exact_game_spatial::work(w, key); }
/// ```
pub struct View<'a> {
    world: &'a World,
    pub(crate) index: &'a Index,
    /// The least and greatest cells that hold a box.
    pub(crate) occupied: Option<(Key, Key)>,
}

/// Entities whose box meets a ball.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Within {
    pub center: Vec3,
    pub radius: f32,
    pub filter: Filter,
}

/// Entities whose box meets a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InBox {
    pub min: Vec3,
    pub max: Vec3,
    pub filter: Filter,
}

/// Up to `k` entities within `max` of a point; `None` for no greatest distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    pub point: Vec3,
    pub max: Option<f32>,
    pub k: usize,
    pub filter: Filter,
}

/// The boxes a ray enters within `max` of its origin; `None` for no greatest
/// distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayRequest {
    pub origin: Vec3,
    pub direction: Vec3,
    pub max: Option<f32>,
    pub filter: Filter,
}

/// An entity, and the distance from the point asked about to its box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub entity: Entity,
    pub distance: f32,
}

/// Where a ray enters an entity's box: the distance along the ray, the point, and
/// the normal of the face it enters through (zero for a ray that starts inside).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub entity: Entity,
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::Within {}
    impl Sealed for super::InBox {}
    impl Sealed for super::Nearest {}
    impl Sealed for super::RayRequest {}
}

/// A request whose candidates a view finds ([`View::candidates`]): the entities
/// whose boxes it touches.
pub trait Ask: sealed::Sealed + Sized {
    /// Each request's candidates, by entity index, into the list of the same
    /// place.
    #[doc(hidden)]
    fn touched(view: &View<'_>, requests: &[Self], out: &mut [Vec<u32>]);
}

impl<'a> View<'a> {
    pub(crate) fn new(world: &'a World, index: &'a Index) -> View<'a> {
        let occupied = index.bounds();
        View {
            world,
            index,
            occupied,
        }
    }

    /// The world the view is of, to read while asking: a caller's own test of
    /// its candidates reads its components here.
    pub fn reader(&self) -> crate::Reader<'a> {
        crate::Reader(self.world)
    }

    /// The box the index holds for an entity, if it holds one.
    pub fn bounds(&self, entity: Entity) -> Option<Aabb> {
        let entry = self.index.entry(entity.index)?;
        (entry.entity == entity).then_some(entry.aabb)
    }

    /// The entities whose boxes the request touches, in entity order, with no
    /// test of any shape within them: a box that meets the ball or the box, a
    /// box the ray enters within its greatest distance, or a box that can hold
    /// one of the `k` nearest shapes within it. That last is each box within
    /// `max` no farther from the point than the `k`th least distance from it to
    /// the farthest point of a box within `max`, so the `k` nearest of any shapes
    /// held within their boxes are among them.
    pub fn candidates<Q: Ask>(&self, request: &Q) -> Vec<Entity> {
        let mut out = [Vec::new()];
        self.candidates_each(std::slice::from_ref(request), &mut out);
        let [out] = out;
        out
    }

    /// [`View::candidates`] for each request, into the result of the same place.
    /// Each cell is looked up once for the batch however many requests reach it,
    /// and for `nearest` once for each ring of the search that reaches it.
    ///
    /// # Panics
    /// When there are not as many results as requests.
    pub fn candidates_each<Q: Ask>(&self, requests: &[Q], out: &mut [Vec<Entity>]) {
        let mut found = self.touched(requests, out.len());
        for (out, found) in out.iter_mut().zip(&mut found) {
            found.sort_unstable();
            out.clear();
            out.extend(found.iter().map(|i| self.entity(*i)));
        }
    }

    fn touched<Q: Ask>(&self, requests: &[Q], results: usize) -> Vec<Vec<u32>> {
        assert_eq!(
            requests.len(),
            results,
            "a batch has one result for each request"
        );
        let mut found = vec![Vec::new(); requests.len()];
        Q::touched(self, requests, &mut found);
        found
    }

    /// Entities whose box meets the ball, in entity order.
    pub fn within(&self, center: Vec3, radius: f32, filter: Filter) -> Vec<Entity> {
        self.candidates(&Within {
            center,
            radius,
            filter,
        })
    }

    /// [`View::within`] for each request, into the result of the same place.
    pub fn within_each(&self, requests: &[Within], out: &mut [Vec<Entity>]) {
        self.candidates_each(requests, out);
    }

    /// Entities whose box meets the box from `min` to `max`, in entity order.
    pub fn in_box(&self, min: Vec3, max: Vec3, filter: Filter) -> Vec<Entity> {
        self.candidates(&InBox { min, max, filter })
    }

    /// [`View::in_box`] for each request, into the result of the same place.
    pub fn in_box_each(&self, requests: &[InBox], out: &mut [Vec<Entity>]) {
        self.candidates_each(requests, out);
    }

    /// Up to `k` entities whose box is within `max` of the point, nearest first:
    /// by the distance from the point to the box, then by entity index.
    pub fn nearest(&self, point: Vec3, max: Option<f32>, k: usize, filter: Filter) -> Vec<Near> {
        let mut out = [Vec::new()];
        let request = Nearest {
            point,
            max,
            k,
            filter,
        };
        self.nearest_each(&[request], &mut out);
        let [out] = out;
        out
    }

    /// [`View::nearest`] for each request, into the result of the same place.
    /// The requests search outward together, ring by ring, and each ring looks a
    /// cell up once however many requests reach it.
    pub fn nearest_each(&self, requests: &[Nearest], out: &mut [Vec<Near>]) {
        let found = self.touched(requests, out.len());
        let (ties, narrow) = (self.index.seeded(Seed::TiesByArrival), self.narrow());
        for ((q, found), out) in requests.iter().zip(found).zip(out) {
            let p = wide(q.point);
            let near = |i: u32| {
                self.index
                    .entry(i)
                    .expect("an entry")
                    .aabb
                    .reach(p, narrow)
                    .0
            };
            let mut best: Vec<(f64, u32)> = found.into_iter().map(|i| (near(i), i)).collect();
            match ties {
                true => best.sort_by(|a, b| a.0.total_cmp(&b.0)),
                false => best.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))),
            }
            best.truncate(q.k);
            out.clear();
            out.extend(best.into_iter().map(|(d, i)| {
                let (entity, distance) = (self.entity(i), root(d) as f32);
                assert!(
                    distance.is_finite() || !self.checked(),
                    "{entity} is {} from the point {:?} a nearest query asks about, farther than \
                     an f32 holds; ask from a nearer point, or with a greatest distance",
                    root(d),
                    q.point
                );
                Near { entity, distance }
            }));
        }
    }

    /// Every box the ray enters within `max` of its origin, by distance along the
    /// ray, then by entity index. The direction need not be of length one.
    pub fn ray(&self, origin: Vec3, direction: Vec3, max: Option<f32>, filter: Filter) -> Vec<Hit> {
        let mut out = [Vec::new()];
        let request = RayRequest {
            origin,
            direction,
            max,
            filter,
        };
        self.ray_each(&[request], &mut out);
        let [out] = out;
        out
    }

    /// [`View::ray`] for each request, into the result of the same place. Each
    /// cell is looked up once for the batch, however many rays reach it.
    pub fn ray_each(&self, requests: &[RayRequest], out: &mut [Vec<Hit>]) {
        let found = self.touched(requests, out.len());
        for ((q, found), out) in requests.iter().zip(found).zip(out) {
            let (o, d, max) = self.cast(q);
            let mut hits: Vec<(f64, u32, Option<usize>)> = found
                .into_iter()
                .filter_map(|i| {
                    let (lo, hi) = self.index.entry(i).expect("an entry").aabb.wide();
                    clip(lo, hi, o, d, max).map(|(t, _, face)| (t, i, face))
                })
                .collect();
            hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            out.clear();
            out.extend(
                hits.into_iter()
                    .map(|(t, i, face)| self.hit(i, o, d, t, face)),
            );
        }
    }

    /// The first box the ray enters within `max` of its origin, as [`View::ray`]
    /// orders them. It stops at the first stretch of the ray past that box.
    pub fn ray_first(
        &self,
        origin: Vec3,
        direction: Vec3,
        max: Option<f32>,
        filter: Filter,
    ) -> Option<Hit> {
        let mut out = [None];
        let request = RayRequest {
            origin,
            direction,
            max,
            filter,
        };
        self.ray_first_each(&[request], &mut out);
        out[0]
    }

    /// [`View::ray_first`] for each request, into the result of the same place.
    /// The rays walk together, stretch by stretch, each stopping past its first
    /// box, and each stretch looks a cell up once however many rays reach it.
    pub fn ray_first_each(&self, requests: &[RayRequest], out: &mut [Option<Hit>]) {
        assert_eq!(
            requests.len(),
            out.len(),
            "a batch has one result for each request"
        );
        let ties = self.index.seeded(Seed::TiesByArrival);
        let mut rays: Vec<First> = requests
            .iter()
            .map(|q| {
                let (o, d, max) = self.cast(q);
                let walk = Walk::new(self, o, d, max);
                First {
                    o,
                    d,
                    max,
                    walk,
                    best: None,
                    budget: self.occupied(),
                }
            })
            .collect();
        let consider = |ray: &mut First, q: &RayRequest, i: u32| {
            let entry = self.index.entry(i).expect("an entry");
            if !self.passes(entry, &q.filter) {
                return;
            }
            let (lo, hi) = entry.aabb.wide();
            if let Some((t, _, face)) = clip(lo, hi, ray.o, ray.d, ray.max) {
                let better = ray
                    .best
                    .is_none_or(|(bt, bi, _)| t < bt || t == bt && i < bi && !ties);
                if better {
                    ray.best = Some((t, i, face));
                }
            }
        };
        for (ray, q) in rays.iter_mut().zip(requests) {
            self.coarse(|i| consider(ray, q, i));
        }
        let (mut jobs, mut fallback) = (Jobs::default(), Vec::new());
        while rays.iter().any(|ray| ray.walk.is_some()) {
            for (r, ray) in rays.iter_mut().enumerate() {
                let Some(walk) = &mut ray.walk else { continue };
                let past = ray.best.is_some_and(|(t, ..)| t < walk.start());
                if past || !walk.step(self, r as u32, &mut ray.budget, &mut jobs, &mut fallback) {
                    ray.walk = None;
                }
            }
            let mut found = Vec::new();
            self.fallback(&fallback, &mut found);
            fallback.clear();
            self.round(&mut jobs, &mut found);
            for (r, i) in found.drain(..) {
                consider(&mut rays[r as usize], &requests[r as usize], i);
            }
        }
        for (ray, out) in rays.into_iter().zip(out) {
            *out = ray
                .best
                .map(|(t, i, face)| self.hit(i, ray.o, ray.d, t, face));
        }
    }

    fn entity(&self, i: u32) -> Entity {
        self.index.entry(i).expect("an index the grid holds").entity
    }

    /// Whether an entry is on a layer the filter names, and is not the one it
    /// leaves out.
    pub(crate) fn passes(&self, entry: &Entry, filter: &Filter) -> bool {
        let layered = entry.layers & filter.layers != 0 || self.index.seeded(Seed::FilterIgnored);
        layered && Some(entry.entity) != filter.except
    }

    /// Whether distances are squared in `f32`, under its seed.
    fn narrow(&self) -> bool {
        self.index.seeded(Seed::Narrow32)
    }

    /// A ray's origin, unit direction and greatest distance, after checking it.
    #[track_caller]
    fn cast(&self, q: &RayRequest) -> (Wide, Wide, f64) {
        self.point("a ray's origin", q.origin);
        self.point("a ray's direction", q.direction);
        let max = self.greatest("a ray's greatest distance", q.max);
        let d = match self.index.seeded(Seed::Unit32) {
            true => Some(wide(q.direction.normalize_or_zero())).filter(|d| magnitude(*d) > 0.0),
            false => unit(q.direction),
        };
        let d = d.unwrap_or_else(|| panic!("a ray's direction is zero; give it a direction"));
        (wide(q.origin), d, max)
    }

    fn hit(&self, i: u32, o: Wide, d: Wide, t: f64, face: Option<usize>) -> Hit {
        let entity = self.entity(i);
        let at = [0, 1, 2].map(|a| (o[a] + d[a] * t) as f32);
        let (distance, point) = (t as f32, Vec3::new(at[0], at[1], at[2]));
        assert!(
            distance.is_finite() && finite(point) || !self.checked(),
            "a ray hits {entity} {t} along it, farther than an f32 holds; cast it from a \
             nearer origin, or with a greatest distance"
        );
        let flipped = self.index.seeded(Seed::NormalInward);
        let normal = face.map_or(Vec3::ZERO, |i| {
            let sign = if (d[i] > 0.0) != flipped { -1.0 } else { 1.0 };
            [Vec3::X, Vec3::Y, Vec3::Z][i] * sign
        });
        Hit {
            entity,
            distance,
            point,
            normal,
        }
    }

    fn checked(&self) -> bool {
        !self.index.seeded(Seed::Unchecked)
    }

    #[track_caller]
    pub(crate) fn point(&self, what: &str, v: Vec3) {
        assert!(
            !self.checked() || finite(v),
            "{what} is {v:?}; ask with every coordinate finite"
        );
    }

    #[track_caller]
    pub(crate) fn distance(&self, what: &str, x: f32) {
        assert!(
            !self.checked() || x.is_finite() && x >= 0.0,
            "{what} is {x}; ask with a finite distance of at least zero"
        );
    }

    /// A greatest distance in `f64`, infinite for none, after checking it.
    #[track_caller]
    pub(crate) fn greatest(&self, what: &str, max: Option<f32>) -> f64 {
        let Some(max) = max else {
            return f64::INFINITY;
        };
        assert!(
            !self.checked() || max.is_finite() && max >= 0.0,
            "{what} is {max}; give a finite distance of at least zero, or `None` for none"
        );
        f64::from(max)
    }

    /// The entries of the coarse list, of the cells the jobs reach and already
    /// `found`, for each request that `test` takes, into its list.
    fn gather(
        &self,
        out: &mut [Vec<u32>],
        jobs: &mut Jobs,
        fallback: Vec<Fallback>,
        test: impl Fn(usize, &Entry) -> bool,
    ) {
        let mut found = Vec::new();
        self.fallback(&fallback, &mut found);
        for r in 0..out.len() as u32 {
            self.coarse(|i| found.push((r, i)));
        }
        self.round(jobs, &mut found);
        for (r, i) in found {
            let entry = self.index.entry(i).expect("an index the grid holds");
            if test(r as usize, entry) {
                out[r as usize].push(i);
            }
        }
    }
}

impl Ask for Within {
    fn touched(view: &View<'_>, requests: &[Within], out: &mut [Vec<u32>]) {
        let (mut jobs, mut fallback) = (Jobs::default(), Vec::new());
        for (r, q) in requests.iter().enumerate() {
            view.point("a within query's center", q.center);
            view.distance("a within query's radius", q.radius);
            let (c, radius) = (wide(q.center), f64::from(q.radius));
            let slack = (magnitude(c) + radius) * SLACK;
            let lo = c.map(|x| x - radius - slack);
            let hi = c.map(|x| x + radius + slack);
            view.range(
                r as u32,
                view.index.cells_of(lo, hi),
                &mut jobs,
                &mut fallback,
            );
        }
        let narrow = view.narrow();
        view.gather(out, &mut jobs, fallback, |r, entry| {
            let q = &requests[r];
            let r2 = f64::from(q.radius) * f64::from(q.radius);
            let bound = if narrow {
                f64::from(q.radius * q.radius)
            } else {
                r2
            };
            let met = entry.aabb.reach(wide(q.center), narrow).0 <= bound;
            met && view.passes(entry, &q.filter)
        });
    }
}

impl Ask for InBox {
    fn touched(view: &View<'_>, requests: &[InBox], out: &mut [Vec<u32>]) {
        let (mut jobs, mut fallback) = (Jobs::default(), Vec::new());
        for (r, q) in requests.iter().enumerate() {
            view.point("an in_box query's min", q.min);
            view.point("an in_box query's max", q.max);
            let ordered =
                (0..3).all(|i| [q.min.x, q.min.y, q.min.z][i] <= [q.max.x, q.max.y, q.max.z][i]);
            assert!(
                !view.checked() || ordered,
                "an in_box query's min {:?} is past its max {:?} on an axis; give the least corner first",
                q.min,
                q.max
            );
            view.range(
                r as u32,
                view.index.cells_of(wide(q.min), wide(q.max)),
                &mut jobs,
                &mut fallback,
            );
        }
        view.gather(out, &mut jobs, fallback, |r, entry| {
            let q = &requests[r];
            let met = entry.aabb.intersects(&Aabb {
                min: q.min,
                max: q.max,
            });
            met && view.passes(entry, &q.filter)
        });
    }
}

impl Ask for RayRequest {
    fn touched(view: &View<'_>, requests: &[RayRequest], out: &mut [Vec<u32>]) {
        let (mut jobs, mut fallback) = (Jobs::default(), Vec::new());
        let casts: Vec<_> = requests.iter().map(|q| view.cast(q)).collect();
        for (r, &(o, d, max)) in casts.iter().enumerate() {
            let mut budget = view.occupied();
            if view.index.seeded(Seed::QueryScansAll) {
                fallback.push((r as u32, None, None));
            } else if let Some(mut walk) = Walk::new(view, o, d, max) {
                while walk.step(view, r as u32, &mut budget, &mut jobs, &mut fallback) {}
            }
        }
        view.gather(out, &mut jobs, fallback, |r, entry| {
            let (o, d, max) = casts[r];
            let (lo, hi) = entry.aabb.wide();
            clip(lo, hi, o, d, max).is_some() && view.passes(entry, &requests[r].filter)
        });
    }
}

/// One `ray_first` request's walk: the ray, the walk left, the first box found,
/// and the keys it may still generate.
struct First {
    o: Wide,
    d: Wide,
    max: f64,
    walk: Option<Walk>,
    best: Option<(f64, u32, Option<usize>)>,
    budget: u64,
}

/// One nearest request's search: the cell of its point, the next ring, the
/// keys it may still generate, the least distances to the farthest points of
/// the `k` nearest boxes, and what it found, with the squares of their
/// distances.
struct Front {
    p: Wide,
    c: Key,
    ring: i64,
    budget: u64,
    max: f64,
    k: usize,
    far: BinaryHeap<u64>,
    found: Vec<(u32, f64)>,
    open: bool,
    last: bool,
}

impl Front {
    /// What a box must be within to be a candidate: the greatest distance, and
    /// the `k`th least distance to the farthest point of a box within it; squared.
    fn bound(&self) -> f64 {
        let kth = match self.far.len() == self.k {
            true => f64::from_bits(*self.far.peek().expect("k of them")),
            false => f64::INFINITY,
        };
        self.max.min(kth)
    }

    fn take(&mut self, i: u32, (near, far): (f64, f64), by_near: bool) {
        if near > self.max {
            return;
        }
        self.found.push((i, near));
        self.far.push(if by_near { near } else { far }.to_bits());
        if self.far.len() > self.k {
            self.far.pop();
        }
    }
}

impl Ask for Nearest {
    fn touched(view: &View<'_>, requests: &[Nearest], out: &mut [Vec<u32>]) {
        let (narrow, by_near) = (view.narrow(), view.index.seeded(Seed::NearByNear));
        let size = f64::from(view.index.size);
        let mut fronts: Vec<Front> = requests
            .iter()
            .map(|q| {
                view.point("the point a nearest query asks about", q.point);
                let max = view.greatest("a nearest query's greatest distance", q.max);
                let p = wide(q.point);
                let c = p.map(|x| view.index.cell(x));
                Front {
                    p,
                    c,
                    ring: view.occupied.map_or(0, |b| apart(c, b)),
                    budget: view.occupied(),
                    max: max * max,
                    k: q.k,
                    far: BinaryHeap::new(),
                    found: Vec::new(),
                    open: q.k > 0 && view.occupied.is_some(),
                    last: false,
                }
            })
            .collect();
        let consider = |front: &mut Front, q: &Nearest, i: u32| {
            let entry = view.index.entry(i).expect("an entry");
            if view.passes(entry, &q.filter) {
                front.take(i, entry.aabb.reach(front.p, narrow), by_near);
            }
        };
        for (front, q) in fronts.iter_mut().zip(requests).filter(|(_, q)| q.k > 0) {
            view.coarse(|i| consider(front, q, i));
        }
        let (mut jobs, mut fallback) = (Jobs::default(), Vec::new());
        let mut read = vec![0i64; requests.len()];
        while fronts.iter().any(|f| f.open) {
            for (q, front) in fronts.iter_mut().enumerate().filter(|(_, f)| f.open) {
                let (c, r) = (front.c, front.ring);
                let b = view.occupied.expect("a grid that holds boxes");
                // Every box not read has all its cells `r` or more cells from `c`,
                // so is more than `r - 1` cells, less rounding, from the point.
                let gone = ((r - 1) as f64 - 1.0 / 16_777_216.0).max(0.0) * size;
                let all = super::search::within(b, cube(c, r - 1)) == Some(b) && r > 0;
                if front.last
                    || all
                    || (gone * gone > front.bound()
                        || view.index.seeded(Seed::ClosedBound) && gone * gone == front.bound())
                {
                    front.open = false;
                    continue;
                }
                let n = view.ring_size(c, r);
                if view.index.seeded(Seed::QueryScansAll)
                    || n > front.budget && !view.index.seeded(Seed::Unbudgeted)
                {
                    fallback.push((q as u32, None, (r > 0).then(|| cube(c, r - 1))));
                    front.last = true;
                } else {
                    front.budget = front.budget.saturating_sub(n);
                    view.index.count(|w| w.keys += n);
                    view.ring(q as u32, c, r, &mut jobs);
                }
                (read[q], front.ring) = (r, r + 1);
            }
            let mut found = Vec::new();
            view.fallback(&fallback, &mut found);
            fallback.clear();
            view.round(&mut jobs, &mut found);
            for (q, i) in found.drain(..) {
                let (front, request) = (&mut fronts[q as usize], &requests[q as usize]);
                let entry = view.index.entry(i).expect("an entry");
                let seen = entry
                    .span
                    .is_some_and(|s| apart(front.c, s) < read[q as usize]);
                if !seen {
                    consider(front, request, i);
                }
            }
        }
        for (front, out) in fronts.into_iter().zip(out) {
            if front.k == 0 && !view.index.seeded(Seed::EmptyBound) {
                continue;
            }
            let bound = front.bound();
            out.extend(
                front
                    .found
                    .into_iter()
                    .filter_map(|(i, d)| (d <= bound).then_some(i)),
            );
        }
    }
}
