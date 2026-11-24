//! What left confirmed ticks, kept until every reader of the session has read it
//! (LLP 1183.000 F2). Making a reader installs [`deliver`] as a plain function: a
//! session no reader is made for calls none of this, and its page links none of it.
#[cfg(any(debug_assertions, exact_sound_seed = "simulation"))]
use crate::core::Tick;
use crate::core::{Checkpoint, Delivery, Lifetime, Outbound, Policy, Sim};
use crate::{refusal, Refusal, Session};
use std::{any::Any, rc::Rc};

/// A delivery is made for the world's lifetime, so the world does not refuse it.
const MADE: &str = "a delivery is made for its world's lifetime";

/// The deliveries a reader may leave unread. One more and the oldest is let go; the
/// reader's next read says how many it lost, then hands it everything kept.
pub const KEPT: u64 = 64;

/// A seeded delivery, refused by the checks of what a reader reads; a release
/// build ignores it.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum Seed {
    /// It delivers for one reader: what this refuses is lost to the rest.
    Keep(fn(&Outbound) -> bool),
    /// It keeps the last delivery alone, which the next replaces, read or not.
    SingleSlot,
    /// It knows a reader by its index alone, whichever session made it, and does not
    /// check the index.
    Unowned,
    /// A load that delivers nothing leaves no replacement.
    QuietLoad,
    /// What left a replaced world is tagged with the world there is now.
    Retag,
    /// A reader that fell behind is told what it lost, and not handed what is kept.
    LostOnly,
    /// It hands over cues as they are simulated, before their ticks are confirmed.
    Early,
}

/// A reader of one session's deliveries, made by [`Session::reader`]. It is that
/// session's alone: another refuses it.
#[derive(Clone, Debug)]
pub struct Reader {
    owner: Rc<()>,
    index: usize,
}

/// One thing a reader reads, in the order it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// What left a confirmed tick of a history: the world made is history 0, and
    /// each load begins the next.
    Out { history: u64, out: Outbound },
    /// A load replaced history `old` by `new`: what follows is the new one's.
    Replaced { old: u64, new: u64 },
}

/// What a reader has not read: how many deliveries it lost, having left more than
/// [`KEPT`] unread, then every entry kept that it had not read, in order; and the
/// history the world is now.
#[derive(Clone, Copy, Debug)]
pub struct Unread<'a> {
    pub lost: u64,
    pub entries: &'a [Entry],
    pub history: u64,
}

#[derive(Default)]
pub(crate) struct Deliveries {
    owner: Rc<()>,
    delivery: Option<(Lifetime, Delivery)>,
    /// Each entry kept, and the number of the delivery it left in.
    held: Vec<Entry>,
    numbers: Vec<u64>,
    /// The next delivery's number, the oldest kept, and the history now.
    next: u64,
    first: u64,
    history: u64,
    /// Each reader's next unread delivery.
    readers: Vec<u64>,
    /// A test's rollback goes back to this; the check build alone exports it.
    pub(crate) checkpoint: Option<Checkpoint>,
    #[cfg(debug_assertions)]
    pub(crate) seed: Option<Seed>,
    #[cfg(any(debug_assertions, exact_sound_seed = "simulation"))]
    simulated: u64,
}

/// The hook a new session holds: none, but in the seed that links the queue into
/// every game, which the page build refuses for a game nothing reads.
#[cfg(not(web_seed_linked))]
pub(crate) const NEW: Option<fn(&mut Session)> = None;
#[cfg(web_seed_linked)]
pub(crate) const NEW: Option<fn(&mut Session)> = Some(deliver);

pub(crate) fn seed(_s: &mut Session, _seed: Seed) {
    #[cfg(debug_assertions)]
    {
        queue(_s).seed = Some(_seed);
    }
}

/// The session's queue, made with the hook that fills it.
pub(crate) fn queue(s: &mut Session) -> &mut Deliveries {
    s.deliver = Some(deliver);
    s.queue.get_or_insert_with(|| Box::<Deliveries>::default());
    of(&mut s.queue).expect("the queue is the session's deliveries")
}

fn of(queue: &mut Option<Box<dyn Any>>) -> Option<&mut Deliveries> {
    queue.as_mut()?.downcast_mut()
}

/// Called after each advance, load and confirmation of a session something reads,
/// and before a load replaces its world.
fn deliver(s: &mut Session) {
    if let (Some(q), Some(sim)) = (of(&mut s.queue), s.sim.as_mut()) {
        q.deliver(sim);
    }
}

/// The reader's unread deliveries, handed to `f` and read; `None` when the session
/// made no such reader.
pub(crate) fn take(
    s: &mut Session,
    reader: &Reader,
    f: &mut dyn FnMut(&Sim, Unread<'_>),
) -> Option<()> {
    let q = of(&mut s.queue)?;
    f(s.sim.as_ref()?, q.unread(reader)?);
    q.read(reader);
    Some(())
}

/// Whether the queue is seeded with a failure: never, in a release build.
macro_rules! seeded {
    ($q:expr, $seed:pat) => {{
        #[cfg(debug_assertions)]
        let on = matches!($q.seed, Some($seed));
        #[cfg(not(debug_assertions))]
        let on = false;
        on
    }};
}

/// Holds confirmation and keeps a checkpoint to go back to.
pub(crate) fn hold(s: &mut Session) {
    let held = s.sim.as_mut().map(|sim| {
        sim.hold_confirmation();
        sim.checkpoint()
    });
    queue(s).checkpoint = held;
}

/// Goes back to the held checkpoint; refuses when none is held, or the world
/// refuses it.
pub(crate) fn rewind(s: &mut Session) -> Result<(), Refusal> {
    queue(s);
    let (Some(q), Some(sim)) = (of(&mut s.queue), s.sim.as_mut()) else {
        return Err(refusal::nothing_held());
    };
    let held = q.checkpoint.as_ref().ok_or_else(refusal::nothing_held)?;
    #[cfg(any(debug_assertions, exact_sound_seed = "simulation"))]
    {
        q.simulated = held.tick().0;
    }
    sim.restore(held).map_err(refusal::refused_error)
}

impl Deliveries {
    fn deliver(&mut self, sim: &mut Sim) {
        let now = sim.lifetime();
        if self.delivery.as_ref().is_none_or(|(l, _)| l != now) {
            // A load: the world is another history's, whether or not anything left.
            if self.delivery.is_some() {
                let (old, new) = (self.history, self.history + 1);
                self.history = new;
                if !seeded!(self, Seed::QuietLoad) {
                    self.push(Entry::Replaced { old, new });
                }
            }
            self.delivery = Some((now.clone(), Delivery::new(now)));
        }
        #[cfg(any(debug_assertions, exact_sound_seed = "simulation"))]
        let out = match cfg!(exact_sound_seed = "simulation") || seeded!(self, Seed::Early) {
            true => self.early(sim),
            false => sim
                .deliver(&mut self.delivery.as_mut().unwrap().1, Policy::Live)
                .expect(MADE),
        };
        #[cfg(not(any(debug_assertions, exact_sound_seed = "simulation")))]
        let out = sim
            .deliver(&mut self.delivery.as_mut().unwrap().1, Policy::Live)
            .expect(MADE);
        #[cfg(debug_assertions)]
        let out: Vec<_> = out
            .into_iter()
            .filter(|o| !matches!(self.seed, Some(Seed::Keep(keep)) if !keep(o)))
            .collect();
        if seeded!(self, Seed::SingleSlot) {
            self.numbers.clear();
            self.held.clear();
        }
        let history = self.history;
        for out in out {
            self.push(Entry::Out { history, out });
        }
        if seeded!(self, Seed::Retag) {
            for e in &mut self.held {
                if let Entry::Out { history: h, .. } = e {
                    *h = history;
                }
            }
        }
        self.next += 1;
        self.trim();
    }

    /// The seeded queue hands over cues as they are simulated, not as confirmed.
    #[cfg(any(debug_assertions, exact_sound_seed = "simulation"))]
    fn early(&mut self, sim: &mut Sim) -> Vec<Outbound> {
        let simulated = std::mem::replace(&mut self.simulated, sim.tick().0);
        let mut probe = sim.checkpoint().open();
        let _ = probe.confirm(Tick(probe.tick().0.saturating_sub(1)));
        let mut fresh = Delivery::new(probe.lifetime());
        let out = probe.deliver(&mut fresh, Policy::Live).expect(MADE);
        let late = |o: &Outbound| matches!(o, Outbound::Cue(c) if c.key.tick.0 >= simulated);
        out.into_iter().filter(late).collect()
    }

    fn push(&mut self, entry: Entry) {
        self.numbers.push(self.next);
        self.held.push(entry);
    }

    pub(crate) fn reader(&mut self) -> Reader {
        self.readers.push(self.next);
        let (owner, index) = (self.owner.clone(), self.readers.len() - 1);
        Reader { owner, index }
    }

    /// Lets go what every reader has read, and what is more than [`KEPT`] old.
    fn trim(&mut self) {
        let read = self.readers.iter().copied().min().unwrap_or(self.next);
        self.first = self.first.max(read).max(self.next.saturating_sub(KEPT));
        let cut = self.numbers.partition_point(|n| *n < self.first);
        self.numbers.drain(..cut);
        self.held.drain(..cut);
    }

    /// What `reader` has not read; `None` for a reader this queue did not make.
    fn unread(&self, reader: &Reader) -> Option<Unread<'_>> {
        let unowned = seeded!(self, Seed::Unowned);
        if !unowned && !Rc::ptr_eq(&reader.owner, &self.owner) {
            return None;
        }
        let at = match unowned {
            true => self.readers[reader.index],
            false => *self.readers.get(reader.index)?,
        };
        let lost = self.first.saturating_sub(at);
        let from = match lost > 0 && seeded!(self, Seed::LostOnly) {
            true => self.held.len(),
            false => self.numbers.partition_point(|n| *n < at),
        };
        let (entries, history) = (&self.held[from..], self.history);
        Some(Unread {
            lost,
            entries,
            history,
        })
    }

    fn read(&mut self, reader: &Reader) {
        self.readers[reader.index] = self.next;
        self.trim();
    }
}
