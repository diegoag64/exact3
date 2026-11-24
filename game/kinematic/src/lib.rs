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
//! What touched at the last update is one resource, [`Touching`]: the sorted
//! list of pairs. A character's state is its [`Character`] and its transform.
//! Nothing else is kept between ticks but what is derived from the list (the
//! pairs by their higher entity), rebuilt after a load, a fork or a restore, and
//! the revision of the last update, which a rollback rewinds and a fork does not
//! import.
#![forbid(unsafe_code)]

mod character;
mod refusal;
pub mod touching;

pub use character::{walk, walk_against, Character, Obstacles, Walked};
pub use touching::{Pair, Touching};

use exact_game_core::data::{DecodeError, Reader as DataReader, SortScratch, Writer};
use exact_game_core::engine::EngineKey;
use exact_game_core::{components, Capability, Cost, Registration, Revision, World};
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

/// The bounds a game registers the crate with.
pub trait Limits: 'static {
    /// The most trigger pairs that touch at once, in the one saved list: each
    /// costs 16 bytes. At least one, and at most [`touching::MOST`], which keeps
    /// the list within 64 KiB.
    const PAIRS: usize;
}

/// Adds the crate's components and its capability to a registration, after
/// [`exact_game_collide::register`].
///
/// A bound of zero does not compile, nor one past what fits 64 KiB:
///
/// ```compile_fail,E0080
/// use exact_game_physics_kinematic::{self as kinematic, Limits};
/// struct None;
/// impl Limits for None {
///     const PAIRS: usize = 0;
/// }
/// let _ = kinematic::register::<None>(exact_game_core::Registration::new());
/// ```
///
/// ```compile_fail,E0080
/// use exact_game_physics_kinematic::{self as kinematic, touching, Limits};
/// struct Past;
/// impl Limits for Past {
///     const PAIRS: usize = touching::MOST + 1;
/// }
/// let _ = kinematic::register::<Past>(exact_game_core::Registration::new());
/// ```
pub fn register<L: Limits>(registration: Registration) -> Registration {
    const {
        assert!(
            L::PAIRS >= 1 && L::PAIRS <= touching::MOST,
            "the pairs that touch at once are at least one and at most `touching::MOST`"
        );
    }
    registration.capability(Some(list()), made::<L>)
}

fn made<L: Limits>(key: EngineKey) -> Box<dyn Capability> {
    Box::new(Kinematic {
        key,
        since: None,
        most: L::PAIRS,
        derived: touching::Derived::default(),
        hits: Vec::new(),
        sort: SortScratch::new(),
        #[cfg(debug_assertions)]
        seeds: 0,
        work: WorkCell::default(),
    })
}

/// The capability: the key it reads marks with, the revision of its last update
/// (none before its first, and none in a fork or after a load until theirs), the
/// bound, what it derives from the saved list, the list a walk's sweeps answer
/// into, and its counted work. Its checkpoint is the revision of the last
/// update before it; it saves nothing.
pub struct Kinematic {
    key: EngineKey,
    since: Option<Revision>,
    most: usize,
    derived: touching::Derived,
    hits: Vec<exact_game_collide::Hit>,
    sort: SortScratch,
    #[cfg(debug_assertions)]
    seeds: u32,
    work: WorkCell,
}

impl Kinematic {
    #[inline]
    pub(crate) fn seeds(&self) -> u32 {
        #[cfg(debug_assertions)]
        return self.seeds;
        #[cfg(not(debug_assertions))]
        0
    }
}

/// A checkpoint of the capability: the revision of the last update before it,
/// and in a development build the seeds, which go with the world into a fork.
#[derive(Clone, Copy)]
struct Mark {
    since: Option<Revision>,
    #[cfg(debug_assertions)]
    seeds: u32,
}

/// Work the crate counts in a development build (LLP 1177.010 W10); zero in a
/// release.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Entities a trigger update looked at again: moved, changed or gone.
    pub looked: u64,
    /// Entries of the saved list and of the pairs by their higher entity read
    /// finding the pairs of those looked at.
    pub visited: u64,
    /// Pairs it tested.
    pub pairs: u64,
    /// Pairs that began or ended, written to the saved list.
    pub written: u64,
    /// Pairs in the saved list when an update wrote it: what the write copies.
    pub published: u64,
}

/// A behaviour broken on purpose, for a check to refuse (LLP 1177.010 W1). It
/// can be injected in a development build only.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// What touched at the last update is read from a copy the capability
    /// keeps, which a load and a restore do not bring back, and not from the
    /// saved list.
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
    /// A trigger update finds an entity's pairs by reading the whole saved list.
    ScansPartners,
    /// A trigger update writes each change as it comes, checking the bound as it
    /// goes.
    BoundPerChange,
    /// A restore into a capability with no revision of its own, a fork's, takes
    /// the checkpoint's.
    ForkKeepsRevision,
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
}

#[inline]
pub(crate) fn has(_seeds: u32, _seed: Seed) -> bool {
    #[cfg(debug_assertions)]
    return _seeds & (1 << _seed as u32) != 0;
    #[cfg(not(debug_assertions))]
    false
}

#[doc(hidden)]
#[cfg(debug_assertions)]
pub fn inject(w: &mut World, seed: Seed) {
    w.capability_mut::<Kinematic>().seeds |= 1 << seed as u32;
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
            #[cfg(debug_assertions)]
            seeds: self.seeds,
        })
    }
    /// Goes back to the checkpoint's revision, so the next update looks at what
    /// moved since the last update before the checkpoint, and at every row of
    /// each page the restore replaced; and forgets what it derived from the saved
    /// list, which the restore replaced. A capability with no revision of its own
    /// is a fork's, over a store that counts revisions of its own: it keeps none,
    /// and its first update looks at everything.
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
        if self.since.is_some() || has(self.seeds(), Seed::ForkKeepsRevision) {
            self.since = mark.since;
        }
        self.derived.forget();
    }
    fn save(&self, _: &mut Writer) {}
    /// Starts over: the next update rebuilds what it derives from the saved list
    /// and looks at every collider.
    fn load(&mut self, _: &mut DataReader) -> Result<(), DecodeError> {
        if !has(self.seeds(), Seed::TouchingOutsideSaved) {
            self.since = None;
            self.derived.forget();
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
