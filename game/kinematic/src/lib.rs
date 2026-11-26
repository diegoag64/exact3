//! Physics with no solver (LLP 1183.000 C6, the kinematic tier): triggers, and a
//! character that walks over ground. Its whole state is saved components, so it
//! rolls back with the world's pages (LLP 1183 D5).
//!
//! A game registers [`exact_game_collide`] and then this crate ([`register`]),
//! gives sensors a [`Collider`](exact_game_collide::Collider) with `sensor` set,
//! and once a tick asks what began or stopped touching them ([`touching::update`]).
//! A character is an entity with a [`Character`] and a transform, moved once a
//! tick by [`walk`].
//!
//! # What is saved
//!
//! What touched at the last update is one resource, [`Touching`]: the pairs, in
//! pages. A character's state is its [`Character`], its [`Body`] if it blocks
//! others, what it stands on if ground carries it ([`Riding`]), and its
//! transform. Nothing else is kept between ticks but what is
//! derived: the pairs by their higher entity, shared with each checkpoint and
//! built after a load; what each source held at the last update; the revisions
//! of the last update and of the bodies last read, which a rollback rewinds and
//! a fork does not import; and the largest body.
#![forbid(unsafe_code)]

mod character;
mod refusal;
pub mod touching;

pub use body::Body;
pub use character::{walk, walk_against, walk_among, walk_each, Character, Walked};
pub use riding::Riding;
pub use touching::{Pair, Touching};

use exact_game_core::data::{DecodeError, Reader as DataReader, SortScratch, Writer};
use exact_game_core::engine::EngineKey;
use exact_game_core::{components, Capability, Cost, PagedMap, Registration, Revision, World};
use std::any::Any;
#[cfg(debug_assertions)]
use std::cell::Cell;

#[derive(Default)]
pub(crate) struct WorkCell(#[cfg(debug_assertions)] Cell<Work>);

impl WorkCell {
    #[inline]
    pub(crate) fn bump(&self, _f: impl FnOnce(&mut Work)) {
        #[cfg(debug_assertions)]
        {
            let mut w = self.0.get();
            _f(&mut w);
            self.0.set(w);
        }
    }
    #[inline]
    pub(crate) fn add(&self, _other: &WorkCell) {
        #[cfg(debug_assertions)]
        {
            let (a, b) = (self.0.get(), _other.0.get());
            self.0.set(Work {
                looked: a.looked + b.looked,
                visited: a.visited + b.visited,
                pairs: a.pairs + b.pairs,
                written: a.written + b.written,
                published: a.published + b.published,
            });
        }
    }
}

components! {
    saved: [Character],
    resources: [Touching],
}

mod body {
    use exact_game_core::{components, Data};

    /// A character's body: its own upright capsule, on the layers `on`, which
    /// stops the walk of every other character whose `touches` names one of
    /// them. A character without one stops no walk but by a collider of its
    /// own. Registered where a game's [`Limits::BODIES`](crate::Limits::BODIES)
    /// asks for it; another refuses it as a component of a list it does not
    /// register.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
    #[data(name = "exact.kinematic.body")]
    pub struct Body {
        pub on: u32,
    }

    components! {
        saved: [Body],
    }
}

mod riding {
    use exact_game_core::math::Vec3;
    use exact_game_core::{components, Data, Entity};

    /// What a character stood on at the end of its last walk, and its place in
    /// that entity's frame (its world pose's): the next walk first sweeps it to
    /// where that place is now, past the entity itself, so ground that moves
    /// carries what stands on it. A walk that ends on an entity with a world
    /// pose sets it, and one that ends on nothing takes it away; written by a
    /// walk alone. Registered where a game's
    /// [`Limits::RIDING`](crate::Limits::RIDING) asks for it.
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "exact.kinematic.riding")]
    pub struct Riding {
        pub ground: Entity,
        pub local: Vec3,
    }

    components! {
        saved: [Riding],
    }
}

/// The bounds a game registers the crate with.
pub trait Limits: 'static {
    /// The most trigger pairs that touch at once: a budget of memory, at least
    /// one. Each pair is a key in the nodes of 16 to 32 that hold the saved
    /// pairs, and again in those of the pairs by their higher entity.
    const PAIRS: usize;
    /// Whether characters have bodies ([`Body`]); a game that gives none
    /// registers none, and its saves hold no column of them.
    const BODIES: bool = false;
    /// Whether ground carries the characters that stand on it ([`Riding`]); a
    /// game whose ground does not move registers none, and links none of it.
    const RIDING: bool = false;
}

/// Adds the crate's components, its paged resource and its capability to a
/// registration, after [`exact_game_collide::register`].
///
/// A budget of zero does not compile:
///
/// ```compile_fail,E0080
/// use exact_game_physics_kinematic::{self as kinematic, Limits};
/// struct None;
/// impl Limits for None {
///     const PAIRS: usize = 0;
/// }
/// let _ = kinematic::register::<None>(exact_game_core::Registration::new());
/// ```
pub fn register<L: Limits>(registration: Registration) -> Registration {
    const {
        assert!(
            L::PAIRS >= 1,
            "the pairs that touch at once are at least one"
        );
    }
    let registration = match L::BODIES {
        true => registration.list(body::list()),
        false => registration,
    };
    let registration = match L::RIDING {
        true => registration.list(riding::list()),
        false => registration,
    };
    registration
        .capability(Some(list()), made::<L>)
        .paged::<Touching>()
}

fn made<L: Limits>(key: EngineKey) -> Box<dyn Capability> {
    Box::new(Kinematic {
        key,
        since: None,
        most: L::PAIRS,
        derived: touching::Derived::default(),
        body: match L::BODIES {
            true => Some(character::BODIES),
            false => None,
        },
        riding: match L::RIDING {
            true => Some(character::RIDES),
            false => None,
        },
        bodies: None,
        reach: 0.0,
        hits: Vec::new(),
        near: Vec::new(),
        sort: SortScratch::new(),
        #[cfg(debug_assertions)]
        seeds: 0,
        work: WorkCell::default(),
    })
}

/// The capability: the key it reads marks with, the revision of its last update
/// (none before its first, and none in a fork or after a load until theirs), the
/// budget, what it derives from the saved pairs, whether there are bodies, the
/// revision they were last read at and the largest one's reach, the lists a
/// walk's sweeps answer into, and its counted work. Its checkpoint is the two revisions and the pairs by
/// their higher entity, shared; it saves nothing.
pub struct Kinematic {
    key: EngineKey,
    since: Option<Revision>,
    most: usize,
    derived: touching::Derived,
    body: Option<character::Bodies>,
    riding: Option<character::Rides>,
    bodies: Option<Revision>,
    reach: f32,
    hits: Vec<exact_game_collide::Hit>,
    near: Vec<exact_game_core::Entity>,
    sort: SortScratch,
    #[cfg(debug_assertions)]
    seeds: u64,
    work: WorkCell,
}

impl Kinematic {
    #[inline]
    pub(crate) fn seeds(&self) -> u64 {
        #[cfg(debug_assertions)]
        return self.seeds;
        #[cfg(not(debug_assertions))]
        0
    }
}

/// A checkpoint of the capability: the revisions of the last update and of the
/// bodies last read before it, the pairs by their higher entity then, what it
/// held of each source then (shared, not copied), and in a development build
/// the seeds, which go with the world into a fork.
struct Mark {
    since: Option<Revision>,
    bodies: Option<Revision>,
    by_high: Option<PagedMap<touching::Pair, ()>>,
    seen: Option<std::rc::Rc<dyn Any>>,
    #[cfg(debug_assertions)]
    seeds: u64,
}

/// Work the crate counts in a development build (LLP 1177.010 W10); zero in a
/// release.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Entities a trigger update looked at again: moved, changed or gone, or a
    /// sensor over what a source changed.
    pub looked: u64,
    /// Searches and entries of the saved pairs and of the pairs by their higher
    /// entity read finding the pairs of those looked at, or building the
    /// second from the first.
    pub visited: u64,
    /// Pairs it tested.
    pub pairs: u64,
    /// Pairs that began or ended, written to the saved pairs.
    pub written: u64,
    /// Rows an update wrote to the saved pairs.
    pub published: u64,
}

/// A behaviour broken on purpose, for a check to refuse (LLP 1177.010 W1). It
/// can be injected in a development build only.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// What touched at the last update is read from a copy the capability
    /// keeps, which a load and a restore do not bring back, and not from the
    /// saved pairs; the pairs by their higher entity are built each update.
    TouchingOutsideSaved,
    /// A walk stops at what it hits, and does not slide along it.
    NoSlide,
    /// A walk climbs a step of any height.
    AnyStep,
    /// A walk moves to every hit less its skin however little that is, and writes
    /// its transform every tick.
    NeverRests,
    /// A trigger update looks at every sensor and collider.
    LooksAtAll,
    /// A trigger update finds an entity's pairs by reading all the saved pairs.
    ScansPartners,
    /// A trigger update writes each change as it comes, checking the bound as it
    /// goes.
    BoundPerChange,
    /// A restore into a capability with no revision of its own, a fork's, takes
    /// the checkpoint's.
    ForkKeepsRevision,
    /// A restore into a capability that has walked and never updated keeps the
    /// revision of the bodies it last read.
    RestoreKeepsBodies,
    /// Two sensors are never a pair, and a pair's layers are the sensor's.
    SensorPairsIgnored,
    /// A walk moves out of the deepest collider it is inside by the depth and a
    /// skin, four times, and keeps wherever that leaves it.
    DeepestAndSkin,
    /// A walk sweeps the capsule itself sixteen skins past its motion, and backs
    /// off from what it meets by the skin over the cosine it meets it at.
    FixedReach,
    /// A walk ignores its character's plane.
    PlaneIgnored,
    /// A walk takes a slope as walkable up to a ten-thousandth below the limit's
    /// cosine.
    SlopeLoose,
    /// A step rises its whole height whatever is above.
    CeilingIgnored,
    /// A trigger update asks for the candidates of what moved on the layers of
    /// some layer, so it misses a collider on none.
    LayeredCandidates,
    /// A walk stores a position it moves to without testing it as rounded.
    Unrounded,
    /// A step raises, advances and lowers along vectors not held to the plane.
    StepUnprojected,
    /// A trigger update writes the saved pairs whole, each pair again.
    PublishesWhole,
    /// A restore forgets the pairs by their higher entity, and the next update
    /// builds them from every saved pair.
    RestoreRebuilds,
    /// A trigger update visits again only what moved, not the sensors over what
    /// a source changed.
    SourceChangeUnseen,
    /// A walk does not see other characters' bodies.
    BodiesIgnored,
    /// A body stops every walk, whatever its layers.
    BodyLayersIgnored,
    /// A walk carries its character by the ground's motion twice.
    CarriedTwice,
    /// `walk_each` walks the characters in the order given.
    EachAsGiven,
    /// A restore keeps what a trigger update last held of each source, not
    /// what it held at the checkpoint.
    ObservationKept,
    /// A trigger update visits nothing for a source that leaves or whose
    /// layers change.
    SourceLeftUnseen,
    /// A walk does not give a body whose collider went its own box again.
    VolumeGoneUnseen,
    /// A walk that reads every body reads only those with no collider.
    VolumesUnread,
    /// A trigger update shown no source keeps what was held of each source
    /// shown before, and their pairs.
    UnsourcedKeepsSeen,
    /// A carry meets the body of the ground that carries.
    GroundBodyMet,
    /// A carry something stopped keeps the place the character had.
    BlockedCarryKept,
    /// A carry is not held to the character's plane.
    CarryOffPlane,
    /// A walk writes where it stands though that is unchanged.
    AnchorRewritten,
    /// A walk puts a body with no collider on no layer only where it gives it
    /// its box, so one given a box of its size keeps every layer.
    LayersWithBox,
    /// A walk saves its place on ground only where the product of the ground's
    /// scales is not zero.
    ScaleProduct,
    /// A trigger update holds one observation of each owner, whatever the
    /// number of its sources shown.
    SourcesByOwner,
}

#[inline]
pub(crate) fn has(_seeds: u64, _seed: Seed) -> bool {
    #[cfg(debug_assertions)]
    return _seeds & (1 << _seed as u64) != 0;
    #[cfg(not(debug_assertions))]
    false
}

#[doc(hidden)]
#[cfg(debug_assertions)]
pub fn inject(w: &mut World, seed: Seed) {
    w.capability_mut::<Kinematic>().seeds |= 1 << seed as u64;
}

/// The crate's counted work since the last [`reset_work`], behind the engine's
/// key.
pub fn work(_w: &World, _: &EngineKey) -> Work {
    #[cfg(debug_assertions)]
    return _w.capability::<Kinematic>().work.0.get();
    #[cfg(not(debug_assertions))]
    Work::default()
}

/// Clears the counted work; requires the engine key a tick is not given.
pub fn reset_work(_w: &World, _: &EngineKey) {
    #[cfg(debug_assertions)]
    _w.capability::<Kinematic>().work.0.set(Work::default());
}

impl Capability for Kinematic {
    fn name(&self) -> &'static str {
        "physics-kinematic"
    }
    /// The revision of the last update: what moved after it and before the
    /// checkpoint is marked after it, on pages a restore keeps or replaces.
    fn checkpoint(&self) -> Box<dyn Any> {
        Box::new(Mark {
            since: self.since,
            bodies: self.bodies,
            by_high: self.derived.by_high.clone(),
            seen: self.derived.seen.clone(),
            #[cfg(debug_assertions)]
            seeds: self.seeds,
        })
    }
    /// Goes back to the checkpoint's revisions, so the next update looks at what
    /// moved since the last update before the checkpoint, and at every row of
    /// each page the restore replaced; to its pairs by their higher entity,
    /// which match the saved pairs the restore brings back; and to what it held
    /// of each source then, so an edit replayed after the restore is a change
    /// again. Each is a reference count: a restore copies nothing. A capability with no
    /// revision of its own, neither an update's nor a walk's, is a fork's, over
    /// a store that counts revisions of its own: it keeps none, and its first
    /// update looks at everything and its first walk reads every body.
    fn restore(&mut self, checkpoint: &dyn Any) {
        let Some(mark) = checkpoint.downcast_ref::<Mark>() else {
            return;
        };
        #[cfg(debug_assertions)]
        {
            self.seeds |= mark.seeds;
        }
        if has(self.seeds(), Seed::TouchingOutsideSaved) {
            return;
        }
        let walked = self.bodies.is_some() && !has(self.seeds(), Seed::RestoreKeepsBodies);
        if self.since.is_some() || walked || has(self.seeds(), Seed::ForkKeepsRevision) {
            self.since = mark.since;
            self.bodies = mark.bodies;
        }
        self.derived.by_high = match has(self.seeds(), Seed::RestoreRebuilds) {
            true => None,
            false => mark.by_high.clone(),
        };
        if !has(self.seeds(), Seed::ObservationKept) {
            self.derived.seen.clone_from(&mark.seen);
        }
    }
    fn save(&self, _: &mut Writer) {}
    /// Starts over: the next update builds what it derives from the saved
    /// pairs and looks at every collider, and the next walk reads every body.
    fn load(&mut self, _: &mut DataReader) -> Result<(), DecodeError> {
        if !has(self.seeds(), Seed::TouchingOutsideSaved) {
            (self.since, self.bodies) = (None, None);
            self.derived.by_high = None;
            self.derived.seen = None;
        }
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Bytes(std::mem::size_of::<Mark>() as u64)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
