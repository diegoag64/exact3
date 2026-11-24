//! A character that walks: an upright capsule moved once a tick, from the
//! geometry alone.
//!
//! # A walk
//!
//! 1. **Out.** A capsule that starts inside colliders is moved out of all of them
//!    together, up to [`OUT`] times: each time by the push that clears every
//!    one it is inside (the deepest first, then what is left of each other's
//!    depth along its normal), by the depths and no more. A push that does not
//!    leave it less deep is not taken. Still inside, it does not move, and
//!    [`Walked::inside`] names the deepest collider it started in: a result a
//!    game acts on (it moves the character, or what it is inside), not a
//!    refusal. Once out, or where it starts within its skin of something by more
//!    than a 64th of the skin, it is moved out to its skin, as far as the skin of
//!    what is in the way allows.
//! 2. **Across.** The motion's level part is swept and slid along what it hits,
//!    up to [`SLIDES`] times. On ground it walks, and against a slope it walks,
//!    the motion is turned along the surface at the same length, so a character
//!    keeps its speed up a ramp. Against anything steeper it is stopped, keeping
//!    what is left along the surface's level direction, so it climbs nothing
//!    steep; a character on ground tries a step first: up by its step height,
//!    across, and down onto ground no higher than its step above where it stood.
//! 3. **Up or down.** The motion's vertical part is swept: it stops on ground it
//!    walks, and slides down along anything steeper.
//! 4. **Snap.** A character that stood on ground and is not going up stays on
//!    ground within its snap distance below: it is swept down by that distance,
//!    sliding off an edge too steep to stand on, and kept there if it then
//!    stands on ground it walks.
//!
//! # The skin
//!
//! Every sweep moves the capsule grown by its skin, so a motion stops where the
//! skin meets a surface: the gap along the surface's normal is the skin, however
//! long the motion and at whatever angle it meets the surface. A motion passes
//! what the capsule starts within the skin of when it does not close on it (at
//! a closing of 2^-20 of its length or less, which covers the rounding of a
//! direction turned along a surface), so it slides along a wall and walks a
//! floor it keeps its skin from. So the gap along a normal is at least the skin,
//! less the sweep's tolerance and the rounding of a position, and less what such
//! passing takes, 2^-20 of a motion at most, until the gap is under the skin by
//! a 64th of it (or by eight steps of the position, far from the origin), when
//! step 1 moves it out.
//!
//! # A position as it is stored
//!
//! A move is tested at the position as rounded to `f32` wherever the rounding
//! could reach a surface: where it is at least half the least gap the move
//! keeps. Where the capsule there overlaps anything, the walk backs off toward
//! where the move began, one representable step of each coordinate at a time, to
//! the first position that overlaps nothing, or makes no move. So far from the
//! origin, where a position's step passes the skin, a character is left inside
//! nothing, though its gap is then what the positions allow.
//!
//! # A plane
//!
//! A character with a plane ([`Character::plane`]) moves in it: its motion, each
//! slide, each leg of a step, the way out and the skin are projected onto the
//! plane, so it is never pushed along the plane's normal. A step's rise is the
//! step height's projection onto the plane: none in a plane whose normal is up,
//! and less in one that leans. With a normal along an axis (a 2D game's `z`) its
//! coordinate on that axis never changes by a bit.
//!
//! # Rest
//!
//! It makes no move toward a surface, and no slide, shorter than an eighth of
//! the skin: pressed into a wall or a corner it comes to rest, its position
//! unchanged bit for bit and its transform not written, so a world can rest. A
//! motion that meets nothing is made whatever its length. A slope is walkable
//! when its normal's cosine with up is at least the slope limit's, less 2^-20,
//! which covers the rounding of a normal in `f32` and is under a tenth of what a
//! thousandth of a degree changes at 45 degrees. Each sweep is the collide
//! crate's, so a walk tests only the colliders near the capsule, passes through
//! sensors and does not see colliders on layers it does not touch. A sweep that
//! answers a distance only known clear ([`Hit::exact`] false) stops the motion
//! there.
//!
//! Ground that moves under a character is not carried: that needs the ground's
//! motion over the tick, which a walk would read from the ground's previous world
//! pose, and the order of walks and of the ground's own moves within a tick.

use crate::{has, Kinematic, Seed};
use exact_game_collide::{self as collide, Cast, Colliders, Filter, Hit, Ray, Shape};
use exact_game_core::data::{shared_sort_by_with, SortScratch};
use exact_game_core::math::{self, Pose, Vec3};
use exact_game_core::{Data, Entity, Transform, World};
use std::cell::RefCell;
use std::slice;

/// Moves out of what a capsule starts inside at most this many times.
pub const OUT: usize = 4;
/// Slides along what a motion hits at most this many times.
pub const SLIDES: usize = 4;

/// How far below the slope limit's cosine a normal's still walks: the rounding
/// of a normal in `f32`.
const SLOPE: f32 = 1.0 / 1_048_576.0;

/// The closing, as a part of a motion's length, at or below which it passes
/// what it starts within the skin of: the rounding of a direction turned along
/// a surface.
const PASSING: f32 = 1.0 / 1_048_576.0;

/// How far within its skin of something, as a part of the skin, a walk starts
/// before it is moved back out to the skin; far from the origin, at least eight
/// steps of the position, so rounding alone does not move a character at rest.
const EASE: f32 = 1.0 / 64.0;

/// Representable steps back toward where a move began that a walk tries before
/// it makes no move.
const BACK: usize = 4;

/// A capsule standing on the world's up axis (`y`), centred at its entity's
/// translation (its bottom is `translation.y - height / 2`):
/// its radius and its whole height (at least twice the radius); the steepest
/// slope it walks, in radians from level (below a right angle); the tallest step
/// it climbs; how far below it stays on ground it walks down onto; the gap it
/// keeps from what it touches (above zero, below the radius); the layers of the
/// colliders that stop it; and the plane it moves in, by its normal, if any.
/// Its entity's rotation does not turn it.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "exact.kinematic.character")]
pub struct Character {
    pub radius: f32,
    pub height: f32,
    pub slope: f32,
    pub step: f32,
    pub snap: f32,
    pub skin: f32,
    pub touches: u32,
    pub plane: Option<Vec3>,
}

impl Character {
    /// A capsule of a radius and a height that walks slopes up to 45 degrees,
    /// climbs steps and snaps down by 0.6 of its radius, keeps a skin of 0.02 of
    /// its radius, is stopped by every layer, and moves in every direction.
    pub fn new(radius: f32, height: f32) -> Character {
        Character {
            radius,
            height,
            slope: core::f32::consts::FRAC_PI_4,
            step: radius * 0.6,
            snap: radius * 0.6,
            skin: radius * 0.02,
            touches: u32::MAX,
            plane: None,
        }
    }

    /// The same character held to the plane through it of normal `normal`.
    pub fn in_plane(self, normal: Vec3) -> Character {
        Character {
            plane: Some(normal),
            ..self
        }
    }

    #[track_caller]
    fn check(&self, e: Entity) {
        let all = [
            self.radius,
            self.height,
            self.slope,
            self.step,
            self.snap,
            self.skin,
        ];
        let plane = self.plane.is_none_or(|n| {
            let finite = n.x.is_finite() && n.y.is_finite() && n.z.is_finite();
            finite && n.normalize_or_zero() != Vec3::ZERO
        });
        let ok = all.iter().all(|x| x.is_finite())
            && self.radius > 0.0
            && self.height >= 2.0 * self.radius
            && (0.0..core::f32::consts::FRAC_PI_2).contains(&self.slope)
            && self.step >= 0.0
            && self.snap >= 0.0
            && self.skin > 0.0
            && self.skin < self.radius
            && plane;
        if !ok {
            crate::refusal::character_invalid(e, *self);
        }
    }
}

/// What a walk did: how far it moved the entity; whether it stands on ground it
/// walks at the end, on which, and that ground's normal (zero when it does not);
/// the first collider that stopped or turned it that it does not stand on; and
/// the collider it is inside and could not be moved out of, when it is (then it
/// did not move). It can gain fields: read it by name.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Walked {
    pub moved: Vec3,
    pub grounded: bool,
    pub ground: Option<Entity>,
    pub normal: Vec3,
    pub hit: Option<Entity>,
    pub inside: Option<Entity>,
}

/// Walks a character by `motion` this tick, and writes its transform's
/// translation where it ends, as a continuous write; a walk that ends where it
/// began writes nothing. It runs the pose step first, so it meets what the tick
/// moved before it (another character walked before it among them) where the
/// tick put it.
///
/// Gravity arrives as motion: a walk moves the character by what it is given and
/// nothing else, so with no motion it stays where it stands, on a slope too
/// steep to stand on too, until the game gives it the fall.
///
/// # Panics
/// Naming the entity: when it has no [`Character`], no transform, or a parent
/// (a character is a root of the hierarchy, so its transform is where it is in
/// the world), or when its character is not one; and on a motion that is not
/// finite. When the collide crate or this one is not registered.
pub fn walk(w: &mut World, e: Entity, motion: Vec3) -> Walked {
    walk_with::<false>(w, e, motion, None)
}
/// Appends contacts from saved geometry such as a tile layer; order is fixed by the character.
pub trait Obstacles {
    fn append_hits(&self, cast: &Cast, hits: &mut Vec<Hit>);
}
/// Walks against world colliders and additional obstacles through the same character sweep.
pub fn walk_against(w: &mut World, e: Entity, motion: Vec3, obstacles: &dyn Obstacles) -> Walked {
    walk_with::<true>(w, e, motion, Some(obstacles))
}
fn walk_with<const EXTRA: bool>(
    w: &mut World,
    e: Entity,
    motion: Vec3,
    obstacles: Option<&dyn Obstacles>,
) -> Walked {
    let c = *w
        .get::<Character>(e)
        .unwrap_or_else(|| crate::refusal::missing_character(e.index, e.generation));
    c.check(e);
    if !(motion.x.is_finite() && motion.y.is_finite() && motion.z.is_finite()) {
        crate::refusal::non_finite_motion(e.index, e.generation, motion.x, motion.y, motion.z);
    }
    if w.parent(e).is_some() {
        crate::refusal::character_has_parent(e.index, e.generation);
    }
    let start = w
        .get::<Transform>(e)
        .unwrap_or_else(|| crate::refusal::missing_transform(e.index, e.generation))
        .0
        .translation;
    let me = w.capability_mut::<Kinematic>();
    let (seeds, hits, sort) = (
        me.seeds(),
        std::mem::take(&mut me.hits),
        std::mem::take(&mut me.sort),
    );
    w.propagate();
    let mut mover = Mover::<EXTRA>::new(collide::of(w), c, e, seeds, hits, sort);
    mover.obstacles = obstacles;
    let (end, walked) = mover.walk(start, motion);
    let (hits, sort) = mover.hits.into_inner();
    let me = w.capability_mut::<Kinematic>();
    (me.hits, me.sort) = (hits, sort);
    if end != start || has(seeds, Seed::NeverRests) {
        w.require_mut::<Transform>(e).0.translation = end;
    }
    walked
}

struct Mover<'a, const EXTRA: bool> {
    view: Colliders<'a>,
    obstacles: Option<&'a dyn Obstacles>,
    c: Character,
    /// The capsule grown by its skin, which every sweep moves.
    shape: Shape,
    /// The capsule itself, which a position is tested with.
    body: Shape,
    filter: Filter,
    /// The cosine of the steepest slope it walks.
    cos: f32,
    /// The least move toward a surface it makes.
    least: f32,
    /// The plane's unit normal.
    plane: Option<Vec3>,
    #[cfg(debug_assertions)]
    seeds: u32,
    /// The hits of the last sweep and sort scratch, kept from walk to walk.
    hits: RefCell<(Vec<Hit>, SortScratch)>,
}

/// A vector's level part.
fn level(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// A motion turned onto the plane of normal `n` (which faces up) at the same
/// length and heading.
fn along(v: Vec3, n: Vec3) -> Vec3 {
    let h = level(v);
    if n.y <= 0.0 || h == Vec3::ZERO {
        return v;
    }
    let lifted = Vec3::new(h.x, -(h.x * n.x + h.z * n.z) / n.y, h.z);
    lifted.normalize_or_zero() * v.length()
}

/// The largest of a position's coordinates, by size.
fn far(v: Vec3) -> f32 {
    v.x.abs().max(v.y.abs()).max(v.z.abs())
}

/// One representable step from `x` toward `to`.
fn toward(x: f32, to: f32) -> f32 {
    match x.partial_cmp(&to) {
        Some(std::cmp::Ordering::Less) => x.next_up(),
        Some(std::cmp::Ordering::Greater) => x.next_down(),
        _ => x,
    }
}

impl<'a, const EXTRA: bool> Mover<'a, EXTRA> {
    fn new(
        view: Colliders<'a>,
        c: Character,
        e: Entity,
        seeds: u32,
        hits: Vec<Hit>,
        sort: SortScratch,
    ) -> Mover<'a, EXTRA> {
        let half_height = c.height * 0.5 - c.radius;
        let body = Shape::Capsule {
            radius: c.radius,
            half_height,
        };
        let shape = match has(seeds, Seed::FixedReach) {
            true => body,
            false => Shape::Capsule {
                radius: c.radius + c.skin,
                half_height,
            },
        };
        Mover {
            view,
            obstacles: None,
            c,
            shape,
            body,
            filter: Filter::layers(c.touches).except(e),
            cos: math::cos(c.slope),
            least: c.skin * 0.125,
            plane: c.plane.map(Vec3::normalize_or_zero),
            #[cfg(debug_assertions)]
            seeds,
            hits: RefCell::new((hits, sort)),
        }
    }

    #[inline]
    fn seeds(&self) -> u32 {
        #[cfg(debug_assertions)]
        return self.seeds;
        #[cfg(not(debug_assertions))]
        0
    }

    /// A vector held to the plane, if there is one.
    fn flat(&self, v: Vec3) -> Vec3 {
        match self.plane {
            Some(n) if !has(self.seeds(), Seed::PlaneIgnored) => v - n * v.dot(n),
            _ => v,
        }
    }

    /// A motion turned along a surface of normal `n` that faces up, at the same
    /// length: by its heading ([`along`]), or in a plane, along the line where
    /// the plane meets the surface, the way the motion leans.
    fn turned(&self, v: Vec3, n: Vec3) -> Vec3 {
        let line = match self.plane {
            Some(m) if !has(self.seeds(), Seed::PlaneIgnored) => m.cross(n).normalize_or_zero(),
            _ => return along(v, n),
        };
        match line.dot(v) {
            _ if line == Vec3::ZERO => self.flat(v),
            d if d < 0.0 => -line * v.length(),
            _ => line * v.length(),
        }
    }

    fn cast(&self, p: Vec3, motion: Vec3, shape: Shape) -> Cast {
        Cast {
            shape,
            pose: Pose {
                translation: p,
                ..Pose::IDENTITY
            },
            motion,
            filter: self.filter,
        }
    }

    /// Every hit of `shape` swept from `p` by `motion`, into the kept list.
    fn sweep_all(&self, p: Vec3, motion: Vec3, shape: Shape) {
        let cast = self.cast(p, motion, shape);
        let mut hits = self.hits.borrow_mut();
        self.view
            .sweep_all_each(slice::from_ref(&cast), slice::from_mut(&mut hits.0));
        if let Some(obstacles) = self.obstacles.filter(|_| EXTRA) {
            obstacles.append_hits(&cast, &mut hits.0);
            let (hits, sort) = &mut *hits;
            exact_game_core::data::shared_sort_by_with(hits, sort, Hit::order);
        }
    }

    /// The first thing the capsule's skin meets as it moves by `motion` from
    /// `p`, passing what it starts within the skin of and does not close on; and
    /// the least gap the move keeps from what it passes, at most the skin.
    fn first(&self, p: Vec3, motion: Vec3) -> (Option<Hit>, f32) {
        self.sweep_all(p, motion, self.shape);
        let length = motion.length();
        let dir = match length > 0.0 {
            true => motion * (1.0 / length),
            false => Vec3::ZERO,
        };
        let mut room = self.c.skin;
        for h in self.hits.borrow().0.iter() {
            let closing = -dir.dot(h.normal);
            if h.distance > 0.0 || closing > PASSING {
                return (Some(*h), room);
            }
            room = room.min(self.c.skin - h.depth - length * closing.max(0.0));
        }
        (None, room)
    }

    /// Where a move from `from` to `to` ends: at `to` as stored, where its
    /// rounding is under half `room`, the least gap the move keeps; otherwise at
    /// `to` if the capsule there overlaps nothing, or at the first position
    /// toward `from`, a representable step of each coordinate at a time, that
    /// overlaps nothing, or at `from`, which overlaps nothing.
    fn commit(&self, from: Vec3, to: Vec3, room: f32) -> Vec3 {
        let rounding = (far(from).max(far(to)) + (to - from).length()) * (1.0 / 2_097_152.0);
        if rounding * 2.0 < room || has(self.seeds(), Seed::Unrounded) {
            return to;
        }
        let mut q = to;
        for _ in 0..=BACK {
            if self.clear(q) {
                return q;
            }
            let next = Vec3::new(
                toward(q.x, from.x),
                toward(q.y, from.y),
                toward(q.z, from.z),
            );
            if next == q {
                break;
            }
            q = next;
        }
        from
    }

    /// Whether the capsule at `q` overlaps nothing deeper than the sweep's
    /// tolerance.
    fn clear(&self, q: Vec3) -> bool {
        self.sweep_all(q, Vec3::ZERO, self.body);
        self.hits.borrow().0.iter().all(|h| h.depth <= 0.0)
    }

    fn walkable(&self, n: Vec3) -> bool {
        let slack = match has(self.seeds(), Seed::SlopeLoose) {
            true => 1e-4,
            false => SLOPE,
        };
        n.y >= self.cos - slack
    }

    /// Whether a move of this length toward a surface, or a slide, is made.
    fn makes(&self, d: f32) -> bool {
        d > self.least || has(self.seeds(), Seed::NeverRests) && d > 0.0
    }

    /// Whether a contact holds the capsule up: ground it walks, or a ledge, the
    /// edge of ground it walks, where the capsule's round foot meets the edge
    /// at a slant. A ledge is told from a steep slope by a ray a skin long, down
    /// from a skin past the contact and a skin above it: on a ledge it meets the
    /// top it walks, on a slope it starts inside, or meets the slope.
    fn supports(&self, h: &Hit) -> bool {
        if self.walkable(h.normal) {
            return true;
        }
        let side = level(h.normal).normalize_or_zero();
        if h.normal.y <= 0.0 || side == Vec3::ZERO {
            return false;
        }
        let skin = self.c.skin;
        let ray = Ray {
            origin: h.point - side * skin + Vec3::new(0.0, skin, 0.0),
            direction: Vec3::new(0.0, -1.0, 0.0),
            max: skin * 2.0,
            filter: self.filter,
        };
        let top = if EXTRA && self.obstacles.is_some() {
            self.sweep_all(
                ray.origin,
                ray.direction * ray.max,
                Shape::Box { half: Vec3::ZERO },
            );
            self.hits.borrow().0.first().copied()
        } else {
            self.view.raycast(&ray)
        };
        top.is_some_and(|top| top.distance > 0.0 && self.walkable(top.normal))
    }

    /// What holds it up: what supports it within a skin past its skin along its
    /// normal, found by a sweep down far enough to meet a ledge whose normal is
    /// a quarter up or more.
    fn ground(&self, p: Vec3) -> Option<Hit> {
        let skin = self.c.skin;
        let hit = self.first(p, Vec3::new(0.0, -8.0 * skin, 0.0)).0?;
        let near = hit.distance * hit.normal.y <= skin;
        (near && self.supports(&hit)).then_some(hit)
    }

    fn walk(&self, start: Vec3, motion: Vec3) -> (Vec3, Walked) {
        let mut p = match self.out(start) {
            Ok(p) => p,
            Err(inside) => {
                let walked = Walked {
                    moved: Vec3::ZERO,
                    grounded: false,
                    ground: None,
                    normal: Vec3::ZERO,
                    hit: None,
                    inside: Some(inside),
                };
                return (start, walked);
            }
        };
        let stood = self.ground(p);
        let mut hit = None;
        // Each part held to the plane on its own, so a plane that leans does not
        // turn the fall into the level part.
        let across = self.flat(level(motion));
        if across != Vec3::ZERO {
            let on = stood.filter(|_| motion.y <= 0.0);
            // Along ground it walks; level off a ledge, which a step climbs.
            let walked = on.filter(|g| self.walkable(g.normal));
            let v = walked.map_or(across, |g| self.turned(across, g.normal));
            let base = on.map(|g| g.point.y);
            p = self.slide(p, v, base, true, &mut hit);
        }
        if motion.y != 0.0 {
            p = self.slide(p, Vec3::new(0.0, motion.y, 0.0), None, false, &mut hit);
        }
        if stood.is_some() && motion.y <= 0.0 && self.ground(p).is_none() {
            let down = Vec3::new(0.0, -self.c.snap, 0.0);
            let snapped = self.slide(p, down, None, false, &mut None);
            if self.ground(snapped).is_some() {
                p = snapped;
            }
        }
        let ground = self.ground(p);
        let walked = Walked {
            moved: p - start,
            grounded: ground.is_some(),
            ground: ground.map(|g| g.entity),
            normal: ground.map_or(Vec3::ZERO, |g| g.normal),
            hit,
            inside: None,
        };
        (p, walked)
    }

    /// What `shape` at `p` is inside, into the kept list, the deepest first; and
    /// the deepest.
    fn within(&self, p: Vec3, shape: Shape) -> Option<Hit> {
        self.sweep_all(p, Vec3::ZERO, shape);
        let mut guard = self.hits.borrow_mut();
        let (hits, sort) = &mut *guard;
        hits.retain(|h| h.depth > 0.0);
        let order: fn(&Hit, &Hit) -> std::cmp::Ordering =
            |a, b| b.depth.total_cmp(&a.depth).then(a.entity.cmp(&b.entity));
        shared_sort_by_with(hits, sort, order);
        hits.first().copied()
    }

    /// Moves out of what the capsule starts inside, all of it together, and then
    /// out to its skin; or names the deepest collider it started inside, where
    /// it cannot be moved out.
    fn out(&self, start: Vec3) -> Result<Vec3, Entity> {
        let skin = self.c.skin;
        #[cfg(debug_assertions)]
        if has(self.seeds(), Seed::DeepestAndSkin) {
            let mut p = start;
            for _ in 0..OUT {
                let Some(h) = self.within(p, self.body) else {
                    break;
                };
                p += h.normal * (h.depth + skin);
            }
            return Ok(p);
        }
        // Within the grown capsule, what the capsule is inside is deeper than
        // the skin.
        let (mut p, mut least, mut first) = (start, f32::INFINITY, None);
        for i in 0..=OUT {
            let Some(deepest) = self.within(p, self.shape).filter(|h| h.depth > skin) else {
                break;
            };
            let named = *first.get_or_insert(deepest.entity);
            let deep = deepest.depth - skin;
            if deep >= least || i == OUT {
                return Err(named);
            }
            least = deep;
            p += self.push(p, skin);
        }
        let within = self.hits.borrow().0.first().map_or(0.0, |h| h.depth);
        let ease = (skin * EASE).max(far(p) * (1.0 / 1_048_576.0));
        match first.is_some() || within > ease {
            true => Ok(self.ease(p)),
            false => Ok(p),
        }
    }

    /// The push that clears every collider in the kept list, the deepest first,
    /// by its depth less `off`: along each one's normal (held to the plane), what
    /// is left of it after the pushes before it, and as much again as the
    /// rounding of a position near `p`.
    fn push(&self, p: Vec3, off: f32) -> Vec3 {
        let mut push = Vec3::ZERO;
        for h in self.hits.borrow().0.iter() {
            let u = self.flat(h.normal).normalize_or_zero();
            let c = u.dot(h.normal);
            if c < 1.0 / 1024.0 {
                continue;
            }
            let left = (h.depth - off - push.dot(h.normal)) / c;
            if left > 0.0 {
                push += u * left;
            }
        }
        let round = far(p) * (1.0 / 4_194_304.0) + push.length() * (1.0 / 1_048_576.0);
        push + push.normalize_or_zero() * round
    }

    /// Out to its skin from what the kept list holds it within the skin of, as
    /// far as the skin of what is in the way allows.
    fn ease(&self, p: Vec3) -> Vec3 {
        let push = self.push(p, 0.0);
        let length = push.length();
        if length == 0.0 {
            return p;
        }
        let (found, room) = self.first(p, push);
        let travel = found.map_or(length, |h| h.distance.min(length));
        match travel > 0.0 {
            true => self.commit(p, p + push * (travel / length), room),
            false => p,
        }
    }

    /// Sweeps `motion` and slides along what it hits. `base` is the height of the
    /// ground it stands on, where it may step.
    fn slide(
        &self,
        mut p: Vec3,
        motion: Vec3,
        base: Option<f32>,
        across: bool,
        hit: &mut Option<Entity>,
    ) -> Vec3 {
        let skin = self.c.skin;
        let mut left = self.flat(motion);
        let (mut planes, mut met) = ([Vec3::ZERO; SLIDES], 0);
        for i in 0..SLIDES {
            let length = left.length();
            if length == 0.0 || i > 0 && !self.makes(length) {
                break;
            }
            let dir = left * (1.0 / length);
            let (found, room, travel) = if has(self.seeds(), Seed::FixedReach) {
                let found = self
                    .view
                    .sweep(&self.cast(p, dir * (length + 16.0 * skin), self.body));
                let back = |h: &Hit| match -dir.dot(h.normal) {
                    cos if cos > 0.0 => skin / cos,
                    _ => f32::INFINITY,
                };
                let travel = found.map_or(length, |h| {
                    exact_game_core::data::refusal::clamp_f32(h.distance - back(&h), 0.0, length)
                });
                (found, skin, travel)
            } else {
                let (found, room) = self.first(p, left);
                (
                    found,
                    room,
                    found.map_or(length, |h| h.distance.min(length)),
                )
            };
            let Some(h) = found.filter(|_| travel < length) else {
                p = self.commit(p, p + left, room);
                break;
            };
            if self.makes(travel) {
                p = self.commit(p, p + dir * travel, room);
            }
            let rest = dir * (length - travel);
            if self.walkable(h.normal) || !across && self.supports(&h) {
                match across {
                    true => left = self.turned(rest, h.normal),
                    false => break,
                }
                continue;
            }
            hit.get_or_insert(h.entity);
            if let Some(base) = base.filter(|_| across) {
                if let Some(q) = self.step(p, level(rest), base) {
                    p = q;
                    break;
                }
            }
            // Across, a wall is slid along level, so it climbs nothing; what faces
            // down is slid along by its own normal, so a ceiling takes no more than
            // the motion's rise.
            let n = match across && h.normal.y >= 0.0 {
                true => self.flat(level(h.normal)).normalize_or_zero(),
                false => self.flat(h.normal).normalize_or_zero(),
            };
            let mut v = rest;
            if v.dot(n) < 0.0 {
                v -= n * v.dot(n);
            }
            for m in &planes[..met] {
                if v.dot(*m) < 0.0 {
                    let crease = m.cross(n).normalize_or_zero();
                    v = crease * v.dot(crease);
                }
            }
            if met < SLIDES {
                planes[met] = n;
                met += 1;
            }
            left = match has(self.seeds(), Seed::NoSlide) {
                true => Vec3::ZERO,
                false => self.flat(v),
            };
        }
        p
    }

    /// Up by the step height, across, and down onto ground it walks no higher
    /// than its step above `base`, each leg held to the plane; `None` where that
    /// does not get it across, or the plane leaves it no rise.
    fn step(&self, p: Vec3, forward: Vec3, base: f32) -> Option<Vec3> {
        let (skin, any) = (self.c.skin, has(self.seeds(), Seed::AnyStep));
        let height = if any { self.c.step * 10.0 } else { self.c.step };
        let hold = |v: Vec3| match has(self.seeds(), Seed::StepUnprojected) {
            true => v,
            false => self.flat(v),
        };
        let lift = hold(Vec3::new(0.0, height, 0.0));
        let reach = lift.length();
        if reach == 0.0 {
            return None;
        }
        let up = lift * (1.0 / reach);
        let (found, room) = match has(self.seeds(), Seed::CeilingIgnored) {
            true => (None, skin),
            false => self.first(p, lift),
        };
        let rise = found.map_or(reach, |h| h.distance.min(reach));
        let forward = hold(forward);
        let length = forward.length();
        if !self.makes(rise) || !self.makes(length) {
            return None;
        }
        let dir = forward * (1.0 / length);
        let raised = self.commit(p, p + up * rise, room);
        // Its foot, raised: what it steps onto is no higher.
        let foot = raised.y - self.c.height * 0.5;
        let (found, room) = self.first(raised, forward);
        let advance = found.map_or(length, |h| h.distance.min(length));
        if !self.makes(advance) {
            return None;
        }
        let over = self.commit(raised, raised + dir * advance, room);
        let fall = rise + self.c.snap;
        let (down, room) = self.first(over, -up * fall);
        let down = down?;
        let low = down.point.y - base <= self.c.step + skin && down.point.y <= foot;
        if !self.supports(&down) || !(low || any) {
            return None;
        }
        Some(self.commit(over, over - up * down.distance.min(fall), room))
    }
}
