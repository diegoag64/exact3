//! What leaves a tick (LLP 1183.000 F2): messages and cues, pending until their
//! tick is confirmed, and delivered once by whoever hosts the simulation.

use crate::data::{self, fnv1a, DecodeError, Hasher};
use crate::sim::Lifetime;
use crate::{Data, Tick};
use exact_game_store::Entity;

/// A message to the app: a topic and a value's canonical bytes.
#[derive(Clone, Debug, PartialEq, Eq, Data)]
pub struct Message {
    pub tick: Tick,
    #[data(owned)]
    pub topic: String,
    #[data(owned)]
    pub payload: Vec<u8>,
}

impl Message {
    /// The value the message carries.
    pub fn value<T: Data>(&self) -> Result<T, DecodeError> {
        data::decode(&self.payload)
    }
}

/// A kind of cue: an id like a component's, declared in a list's `cues:`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CueKind {
    pub id: u64,
    pub name: &'static str,
}

impl CueKind {
    pub const fn named(name: &'static str) -> CueKind {
        CueKind {
            id: fnv1a(name.as_bytes()),
            name,
        }
    }
}

/// What makes a cue the same cue on a re-simulation: its tick, its kind, its source
/// and its place among that source's cues of that kind in the tick. A cue that is
/// absent the second time does not shift another's key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Data)]
pub struct CueKey {
    pub tick: Tick,
    pub kind: u64,
    pub source: Option<Entity>,
    pub n: u32,
}

/// A one-shot effect: a sound, a haptic, a flash. Its payload is a value's
/// canonical bytes.
#[derive(Clone, Debug, PartialEq, Eq, Data)]
pub struct Cue {
    pub key: CueKey,
    #[data(owned)]
    pub payload: Vec<u8>,
}

impl Cue {
    /// The value the cue carries.
    pub fn value<T: Data>(&self) -> Result<T, DecodeError> {
        data::decode(&self.payload)
    }
}

/// What a delivery hands to its host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outbound {
    Message(Message),
    Cue(Cue),
    /// A cue of a replay: played as presentation, and labelled so.
    Replayed(Cue),
}

/// How a host takes what left confirmed ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Messages and cues leave, each once.
    Live,
    /// Nothing leaves and nothing is recorded: a candidate that may yet be dropped.
    Staged,
    /// Messages are suppressed; cues are returned as [`Outbound::Replayed`].
    Replay,
}

/// What a tick emitted and no delivery has taken, in order, with the digest of
/// everything ever emitted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Outbox {
    pub messages: Vec<Message>,
    pub cues: Vec<Cue>,
    pub digest: u64,
    counts: Counts,
}

impl Outbox {
    fn fold(&mut self, kind: u64, bytes: &[u8]) {
        let mut hash = Hasher::new();
        hash.u64(self.digest);
        hash.u64(kind);
        hash.bytes(bytes);
        self.digest = hash.finish();
    }

    pub fn message(&mut self, message: Message) {
        self.fold(1, &data::encode(&message));
        self.messages.push(message);
    }

    /// Appends a cue, giving it its place among its source's cues of its kind in
    /// its tick.
    /// `scan` is the seeded numbering, by every earlier cue, and `search` the
    /// seeded search of the history at a new tick; `steps` counts the cues and
    /// slots a number was found from.
    pub fn cue(
        &mut self,
        (tick, kind, source): (Tick, u64, Option<Entity>),
        payload: Vec<u8>,
        ((scan, search), steps): ((bool, bool), &mut u64),
    ) -> CueKey {
        let mut key = CueKey {
            tick,
            kind,
            source,
            n: 0,
        };
        key.n = if cfg!(debug_assertions) && scan {
            *steps += self.cues.len() as u64;
            let same = |c: &&Cue| (c.key.tick, c.key.kind, c.key.source) == (tick, kind, source);
            self.cues.iter().filter(same).count() as u32
        } else {
            self.counts.next(&self.cues, key, (search, steps))
        };
        let cue = Cue { key, payload };
        self.fold(2, &data::encode(&cue));
        self.cues.push(cue);
        key
    }

    /// Takes what was emitted in ticks before `confirmed`: messages in order, then
    /// cues in order.
    pub fn take(&mut self, confirmed: u64) -> (Vec<Message>, Vec<Cue>) {
        let (messages, cues) = self.confirmed(confirmed);
        (
            self.messages.drain(..messages).collect(),
            self.cues.drain(..cues).collect(),
        )
    }

    /// Drops in place what `take` would hand over, for a host that reads none.
    pub fn discard(&mut self, confirmed: u64) {
        let (messages, cues) = self.confirmed(confirmed);
        self.messages.drain(..messages);
        self.cues.drain(..cues);
    }

    fn confirmed(&mut self, confirmed: u64) -> (usize, usize) {
        let messages = self
            .messages
            .iter()
            .take_while(|m| m.tick.0 < confirmed)
            .count();
        let cues = self
            .cues
            .iter()
            .take_while(|c| c.key.tick.0 < confirmed)
            .count();
        if cues > 0 {
            self.counts.tick = None;
        }
        (messages, cues)
    }
}

/// Where the latest cue of each kind and source in one tick is in the outbox, so
/// a cue is numbered in constant time: an open-addressed table of indices, at most
/// half full, probed from its key's hash. A clone starts empty, and so does a
/// table whose outbox was taken from: the next cue rebuilds it from its tick's.
#[derive(Debug, Default)]
struct Counts {
    tick: Option<Tick>,
    first: usize,
    slots: Vec<u32>,
}

impl Clone for Counts {
    fn clone(&self) -> Self {
        Counts::default()
    }
}

impl PartialEq for Counts {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Counts {}

impl Counts {
    /// The number of the next cue of `key` (whose `n` is ignored) in `cues`. A
    /// tick after the last cue's starts at the end; another is searched for.
    fn next(&mut self, cues: &[Cue], key: CueKey, (search, steps): (bool, &mut u64)) -> u32 {
        if self.tick != Some(key.tick) {
            count(steps, 1);
            let first = match cues.last() {
                Some(last) if (cfg!(debug_assertions) && search) || last.key.tick >= key.tick => {
                    cues.partition_point(|c| {
                        count(steps, 1);
                        c.key.tick < key.tick
                    })
                }
                _ => cues.len(),
            };
            (self.tick, self.first) = (Some(key.tick), first);
            self.slots.clear();
        }
        let held = cues.len().saturating_sub(self.first);
        if held >= self.slots.len() >> 1 {
            let mut size = self.slots.len().max(4) << 2;
            while held >= size >> 1 {
                size <<= 2;
            }
            count(steps, size as u64);
            self.slots = vec![u32::MAX; size];
            for (i, cue) in cues.iter().enumerate().skip(self.first) {
                let at = self.slot(cues, cue.key, steps);
                self.slots[at] = i as u32;
            }
        }
        let at = self.slot(cues, key, steps);
        let n = cues.get(self.slots[at] as usize);
        self.slots[at] = cues.len() as u32;
        n.map_or(0, |c| c.key.n.saturating_add(1))
    }

    /// The slot of `key`'s kind and source, or the empty one it would take.
    fn slot(&self, cues: &[Cue], key: CueKey, steps: &mut u64) -> usize {
        let source = key.source.map_or(u64::MAX, |e| {
            u64::from(e.index) << 32 | u64::from(e.generation)
        });
        let hash = (key.kind ^ source.wrapping_mul(0x9e37_79b9_7f4a_7c15))
            .wrapping_mul(0xff51_afd7_ed55_8ccd);
        let (mask, mut at) = (self.slots.len().wrapping_sub(1), (hash >> 32) as usize);
        loop {
            at &= mask;
            count(steps, 1);
            match self.slots.get(at).and_then(|slot| cues.get(*slot as usize)) {
                Some(c) if (c.key.kind, c.key.source) != (key.kind, key.source) => {
                    at = at.wrapping_add(1)
                }
                _ => return at,
            }
        }
    }
}

/// Adds `n` to the cues and slots a number was found from, in a development
/// build; a release counts nothing and keeps no code for it.
#[inline(always)]
fn count(steps: &mut u64, n: u64) {
    if cfg!(debug_assertions) {
        *steps += n;
    }
}

/// Which ticks' messages and cues a host has taken from one history.
///
/// It belongs to whoever hosts the simulation, and to one [`Lifetime`]: a
/// simulation of another history refuses it.
#[derive(Clone, Debug)]
pub struct Delivery {
    pub(crate) lifetime: Lifetime,
    /// Every tick before this one was delivered.
    pub(crate) through: u64,
}

impl Delivery {
    pub fn new(lifetime: &Lifetime) -> Delivery {
        Delivery {
            lifetime: lifetime.clone(),
            through: 0,
        }
    }
}
