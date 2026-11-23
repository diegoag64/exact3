//! Reported activity (LLP 1183.001 A19), read from marks and queues.

use crate::input::InputKind;
use crate::looks::Owner;
use crate::sim::Sim;
use crate::Tick;
use exact_game_store::{Entity, Fault};

/// A component with rows that were marked, or a resource that was written, and
/// that no present has shown since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marked {
    /// The component's or the resource's name.
    pub name: &'static str,
    /// How many rows are marked: written, inserted or removed. One for a resource.
    pub rows: usize,
    /// The first eight of them that are alive, in entity order.
    pub entities: Vec<Entity>,
}

/// Messages or cues that a tick emitted and no delivery has taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    /// Emitted by ticks that are not confirmed yet.
    pub unconfirmed: usize,
    /// Confirmed, and waiting for a delivery to take them.
    pub untaken: usize,
}

/// A look whose value is still changing ([`crate::Look::until`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub owner: Owner,
    /// The look's name.
    pub look: &'static str,
    /// The tick the track ends at.
    pub ends: Tick,
}

/// Activity reported by marks and queues. Empty means none of these causes is
/// pending; it makes no promise about a tick that acts on the clock alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Awake {
    /// Components and resources marked since the last present.
    pub marked: Vec<Marked>,
    /// Each tick that has input queued for it, with how many events. A change of
    /// arguments is counted in `arguments`.
    pub input: Vec<(Tick, usize)>,
    pub messages: Waiting,
    pub cues: Waiting,
    /// The looks whose tracks run past the tick that runs next, by owner.
    pub tracks: Vec<Running>,
    /// Changes of arguments queued for ticks that have not run.
    pub arguments: usize,
}

impl Awake {
    /// Whether nothing this report covers is pending.
    pub fn is_empty(&self) -> bool {
        *self == Awake::default()
    }
}

impl Sim {
    /// Reported activity: the rows and resources marked, the
    /// input and the changes of arguments queued, what was emitted and not handed
    /// over, and the looks whose tracks still run.
    ///
    /// It scans marks and queues without encoding or hashing world values.
    /// Like a present, it closes writes to the pages being written.
    pub fn why_awake(&self) -> Awake {
        self.whole();
        let (world, work) = (&self.world, self.world.store.work());
        if work.fault(Fault::AwakeWalksWorld) {
            self.hash_uncached();
        }
        let mut awake = Awake::default();
        let since = if work.fault(Fault::AwakeBeforePresent) {
            self.tools.began.min(self.presented())
        } else {
            self.presented()
        };
        awake.marked = crate::engine::marks(world, &world.key).activity(since);
        let arguments = |kind: &InputKind| matches!(kind, InputKind::Arguments(_));
        for event in self.input.pending.queued().filter(|e| !arguments(&e.kind)) {
            match awake.input.last_mut() {
                Some((at, events)) if *at == event.at => *events += 1,
                _ => awake.input.push((event.at, 1)),
            }
        }
        let confirmed = self.confirmed_through().map_or(0, |tick| tick.0 + 1);
        let waiting = |ticks: &mut dyn Iterator<Item = Tick>| {
            let mut waiting = Waiting::default();
            for tick in ticks {
                match tick.0 < confirmed {
                    true => waiting.untaken += 1,
                    false => waiting.unconfirmed += 1,
                }
            }
            waiting
        };
        let outbox = world.outbox.borrow();
        awake.messages = waiting(&mut outbox.messages.iter().map(|m| m.tick));
        awake.cues = waiting(&mut outbox.cues.iter().map(|c| c.key.tick));
        let running = self.looks().running(self.tick());
        awake.tracks = running
            .map(|(owner, look, ends)| Running {
                owner: owner.clone(),
                look: world.schema.name(look).unwrap_or("a look in no list"),
                ends,
            })
            .collect();
        awake.arguments = self.queued.len();
        awake
    }
}
