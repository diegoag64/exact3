//! The one recording rule a host records under (LLP 1183.008.000 W2): what each policy keeps
//! and refuses, and the door a host's events pass through on their way into the world.
use crate::{fault, refusal, Error, Recorder};
use exact_game_core::data::{Data, Reader, Shape};
use exact_game_core::{Game, InputEvent, InputKind, Sim};

/// What a recording keeps and refuses: a value a host chooses. Every policy hashes each 64
/// ticks and refuses a content edit at the door ([`Recorder::input`]). What a pointer's
/// events admit is the host's rule, applied before the door, so a recording stores what
/// the world admitted, taped or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Every frame from a starting save. A [`crate::History`] keeps its checkpoints.
    History,
    /// The whole run from tick zero, with no starting save, refusing every arguments frame
    /// that changes more than the field at `pause` in the game's `Args` ([`Policy::claim`]):
    /// a claimed run's inputs are a player's alone.
    Claim { pause: Option<u32> },
    /// Two saves `every` ticks apart (a multiple of 64), and the frames since the older.
    Rolling { every: u64 },
}

impl Policy {
    /// The claim policy for game `G`, whose registration names `pause` its pause field
    /// (`Registration::pause`), or names none.
    ///
    /// # Panics
    /// Where `pause` is not a `bool` field of `G::Args`: name the field the game registers.
    pub fn claim<G: Game>(pause: Option<&str>) -> Policy {
        let pause = pause.map(|name| {
            let Shape::Record(record) = G::Args::shape() else {
                panic!("a game with a pause field has a record of arguments");
            };
            let at = record.fields.iter().position(|f| f.name == name);
            let at = at.filter(|at| record.fields[*at].shape == Shape::Bool);
            at.expect("name the `bool` field of `Args` the game registers as its pause") as u32
        });
        Policy::Claim { pause }
    }
}

/// The rule's state beside a recording: its policy, and for a claim the arguments in force
/// and their shape.
pub(crate) struct Rule {
    pub(crate) policy: Policy,
    args: Vec<u8>,
    shape: Shape,
    /// A rolling recording's newer save, and its tick.
    pub(crate) newer: Option<(exact_game_core::Tick, Vec<u8>)>,
}

impl Rule {
    pub(crate) fn new(policy: Policy, args: Vec<u8>, shape: Shape) -> Rule {
        Rule {
            policy,
            args,
            shape,
            newer: None,
        }
    }

    /// Refuses what the policy refuses of an event queued at `tick`; notes the arguments it
    /// keeps where `note`. The seed keeps any arguments.
    pub(crate) fn check(
        &mut self,
        e: &InputEvent,
        tick: u64,
        note: bool,
        _seed: bool,
    ) -> Result<(), Error> {
        let Policy::Claim { pause } = self.policy else {
            return Ok(());
        };
        match &e.kind {
            InputKind::Content { .. } => Err(refusal::claim_content(tick)),
            InputKind::Arguments(bytes)
                if !_seed && !pause_only(&self.shape, pause, &self.args, bytes) =>
            {
                Err(refusal::claim_arguments(tick))
            }
            InputKind::Arguments(bytes) if note => {
                self.args.clone_from(bytes);
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// Whether `now` differs from `was` in the field at `pause` alone.
fn pause_only(shape: &Shape, pause: Option<u32>, was: &[u8], now: &[u8]) -> bool {
    let (Some(pause), Shape::Record(record)) = (pause, shape) else {
        return false;
    };
    let (mut a, mut b) = (Reader::new(was), Reader::new(now));
    for (i, field) in record.fields.iter().enumerate() {
        let (from_a, from_b) = (a.position(), b.position());
        if field.shape.skip(&mut a).is_err() || field.shape.skip(&mut b).is_err() {
            return false;
        }
        if i as u32 != pause && was[from_a..a.position()] != now[from_b..b.position()] {
            return false;
        }
    }
    a.is_empty() && b.is_empty()
}

impl Recorder {
    /// The door a host's event passes through into the world under the recording's rule:
    /// what the policy refuses is refused here and never queued. Every policy refuses a
    /// content edit (E0965) until a capsule carries content. A detached recorder refuses
    /// every event (E0514).
    pub fn input(&mut self, sim: &mut Sim, event: InputEvent) -> Result<(), Error> {
        self.recording()?;
        let any = fault!(self, ClaimAnyArguments);
        if let Some(rule) = self.rule.as_mut() {
            rule.check(&event, sim.tick().0, false, any)?;
            let content = matches!(event.kind, InputKind::Content { .. });
            if content && fault!(self, ContentDropped) {
                return Ok(());
            }
            if content && !fault!(self, ContentAdmitted) {
                return Err(refusal::content_edit());
            }
        }
        sim.input(event).map_err(crate::cause::call)
    }

    /// Before a tick: takes from the world's queue what the tick will admit, so a panic in
    /// the tick leaves it recorded.
    pub fn before(&mut self, sim: &mut Sim) -> Result<(), Error> {
        self.recording()?;
        #[cfg(test)]
        if fault!(self, QueuedRecordedAgain) && self.seen == 0 && self.capsule.records.is_empty() {
            let tick = sim.tick();
            self.queued
                .extend(sim.holding().into_iter().map(|e| (tick, e)));
        }
        self.take(sim)
    }

    /// Takes the events queued since the last take, with the tick each was queued at.
    pub(crate) fn take(&mut self, sim: &Sim) -> Result<(), Error> {
        let queued = sim.inputs_queued(self.seen).or_else(|e| {
            if fault!(self, StaleCursor) {
                Err(e)
            } else {
                sim.inputs_queued(0)
            }
        });
        self.queued.extend(queued.map_err(refusal::cursor)?);
        self.seen = sim.input_cursor();
        Ok(())
    }
}

/// A capsule that supplies a world's inputs (W2's source): before each tick it queues the
/// frames recorded for that tick, after it checks the recorded hash, and while it supplies
/// it refuses every live event (E0518). It joins a session as a recorder does.
pub struct Supply {
    capsule: crate::Capsule,
    /// The tick whose frames are queued.
    fed: Option<exact_game_core::Tick>,
    #[cfg(test)]
    pub(crate) fault: crate::Fault,
}

impl Supply {
    /// Validates `capsule` before supplying `sim`; refuses a world not at its start (E0979).
    pub fn new(capsule: crate::Capsule, sim: &Sim) -> Result<Self, Error> {
        capsule.validate(&crate::codec::CodecOptions::default())?;
        if sim.tick() != capsule.header().start_tick {
            return Err(refusal::outside(sim.tick().0));
        }
        Ok(Self {
            capsule,
            fed: None,
            #[cfg(test)]
            fault: crate::Fault::None,
        })
    }
    /// Refuses a live event: the capsule supplies the world's inputs.
    pub fn input(&mut self, sim: &mut Sim, event: InputEvent) -> Result<(), Error> {
        match fault!(self, SupplyAdmitsLive) {
            true => sim.input(event).map_err(crate::cause::call),
            false => Err(refusal::supplied(event.at.0)),
        }
    }
    /// Queues the frames recorded for the tick that runs next, once; refuses a tick past
    /// the capsule's end (E0979).
    pub fn before(&mut self, sim: &mut Sim) -> Result<(), Error> {
        let tick = sim.tick();
        if tick >= self.capsule.end_tick() {
            return Err(refusal::outside(tick.0));
        }
        if self.fed.replace(tick) != Some(tick) {
            for e in self
                .capsule
                .record(tick)
                .frames
                .iter()
                .flat_map(crate::Frame::events)
            {
                sim.input(e.clone()).map_err(crate::cause::call)?;
            }
        }
        Ok(())
    }
    /// Refuses a hash or emitted digest that differs from the one recorded (E0982).
    pub fn after(&mut self, sim: &mut Sim) -> Result<(), Error> {
        let Some(tick) = sim.tick().0.checked_sub(1) else {
            return Ok(());
        };
        let r = self.capsule.record(exact_game_core::Tick(tick));
        if r.hash.is_some_and(|h| h != sim.hash())
            || r.emitted.is_some_and(|e| e != sim.emitted_digest())
        {
            return Err(refusal::hash_differs(tick));
        }
        Ok(())
    }
}
