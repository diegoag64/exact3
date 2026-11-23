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
#[derive(Clone, Debug, Default, PartialEq, Eq, Data)]
pub(crate) struct Outbox {
    #[data(owned)]
    pub messages: Vec<Message>,
    #[data(owned)]
    pub cues: Vec<Cue>,
    pub digest: u64,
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
    pub fn cue(
        &mut self,
        tick: Tick,
        kind: u64,
        source: Option<Entity>,
        payload: Vec<u8>,
    ) -> CueKey {
        let same = |c: &&Cue| c.key.tick == tick && c.key.kind == kind && c.key.source == source;
        let key = CueKey {
            tick,
            kind,
            source,
            n: self.cues.iter().filter(same).count() as u32,
        };
        let cue = Cue { key, payload };
        self.fold(2, &data::encode(&cue));
        self.cues.push(cue);
        key
    }

    /// Takes what was emitted in ticks before `confirmed`: messages in order, then
    /// cues in order.
    pub fn take(&mut self, confirmed: u64) -> (Vec<Message>, Vec<Cue>) {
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
        (
            self.messages.drain(..messages).collect(),
            self.cues.drain(..cues).collect(),
        )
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
