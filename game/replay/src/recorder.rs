use crate::{
    capsule::{schema, shapes},
    codec::{MAGIC, MAX_CAPSULE_BYTES},
    fault, refusal, Capsule, Error, Frame, Header, Record,
};
use exact_game_core::{InputRecording, Lifetime, Sim, Tick};

/// The bytes a part with this payload takes in a capsule: its tag, its flag, its length.
const fn part(payload: usize) -> usize {
    7 + payload
}

/// One confirmed tick's growth of a recording, made and measured before it is kept.
pub(crate) struct Growth {
    record: Option<Record>,
    save: Option<(Tick, Vec<u8>)>,
    pub(crate) end: Tick,
    pub(crate) chain: u64,
    /// The bytes the capsule encodes to with this tick kept.
    pub(crate) len: usize,
}

/// Appends only confirmed ticks. Ordinary callers observe after each step;
/// a rollback driver supplies its retained post-tick state on confirmation.
/// A recording holds at most [`MAX_CAPSULE_BYTES`]: it measures each tick before keeping it,
/// and refuses the tick that would carry it over, and every tick after, so what it holds
/// encodes, decodes and replays.
pub struct Recorder {
    pub(crate) capsule: Capsule,
    pub(crate) seen: usize,
    pub(crate) chain: u64,
    /// The bytes `finish().encode()` writes.
    pub(crate) len: usize,
    /// The refusal of the tick that would have carried the capsule over its limit.
    pub(crate) full: Option<Error>,
    _recording: InputRecording,
    lifetime: Lifetime,
    /// The seed the byte limit's check refuses: growth kept unaccounted.
    #[cfg(debug_assertions)]
    unaccounted: bool,
    #[cfg(test)]
    pub(crate) fault: crate::Fault,
}
impl Recorder {
    /// Starts a recording from the simulation's state. Refuses a starting save whose capsule
    /// is over [`MAX_CAPSULE_BYTES`] before anything is recorded (E0958): record from a
    /// smaller world.
    pub fn start(sim: &Sim, hash_every: u64) -> Result<Self, Error> {
        assert!(hash_every > 0, "use a nonzero recording interval");
        assert!(
            hash_every <= crate::capsule::HASH_INTERVAL_CEILING,
            "use a recording interval of at most 64 ticks: a capsule with a longer one is refused"
        );
        let save = sim.save();
        let info = Sim::inspect(&save).expect("core save reader reads core output");
        let capsule = Capsule {
            #[cfg(test)]
            fault: crate::Fault::None,
            header: Header {
                identity: info.identity,
                schema: schema(&info.description),
                input_shapes: shapes(&info.description),
                tick_rate: info.description.tick_rate,
                seed: info.seed,
                chance: info.description.chance,
                initial_arguments: info.arguments,
                start_tick: info.tick,
                end_tick: info.tick,
                hash_every,
                checkpoint_every: 0,
                chain_version: 1,
            },
            starting_save: Some(save),
            records: vec![],
            checkpoints: vec![],
            original: None,
        };
        let parts = capsule
            .parts()
            .iter()
            .map(|p| part(p.bytes.len()))
            .sum::<usize>();
        let len = MAGIC.len() + parts + part(8);
        if len > MAX_CAPSULE_BYTES {
            return Err(refusal::starting_save_size(len, MAX_CAPSULE_BYTES));
        }
        Ok(Self {
            capsule,
            seen: 0,
            chain: 0,
            len,
            full: None,
            _recording: sim.record_inputs(),
            lifetime: sim.lifetime().clone(),
            #[cfg(debug_assertions)]
            unaccounted: false,
            #[cfg(test)]
            fault: crate::Fault::None,
        })
    }
    /// The seed the byte limit's check refuses: this recorder keeps every tick unmeasured.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_unaccounted(&mut self) {
        self.unaccounted = true;
    }
    /// Refuses skipped observations, speculative ticks and a different history.
    pub fn observe(&mut self, sim: &Sim) -> Result<(), Error> {
        self.observe_content(sim, false)
    }
    fn observe_content(&mut self, sim: &Sim, _seed: bool) -> Result<(), Error> {
        if let Some(e) = &self.full {
            return Err(e.clone());
        }
        if *sim.lifetime() != self.lifetime {
            return Err(refusal::recorder_history());
        }
        if sim.tick() == self.capsule.end_tick() {
            return Ok(());
        }
        if sim.confirmed_through() != sim.tick().0.checked_sub(1).map(Tick)
            && !fault!(self, RecordUnconfirmed)
        {
            return Err(refusal::observe_unconfirmed());
        }
        let tick = self.capsule.end_tick();
        let mut frames: Vec<Frame> = Vec::new();
        for (queued, e) in sim
            .inputs_queued(self.seen)
            .or_else(|e| {
                if fault!(self, StaleCursor) {
                    Err(e)
                } else {
                    sim.inputs_queued(0)
                }
            })
            .map_err(refusal::cursor)?
        {
            if queued != tick {
                return Err(refusal::skipped_tick());
            }
            validate_content(std::iter::once(&e), _seed)?;
            let ordinal = frames.len() as u64;
            let frame = match crate::events::category(&e) {
                21 => Frame::Arguments {
                    tick,
                    ordinal,
                    events: vec![],
                },
                22 => Frame::Messages {
                    tick,
                    ordinal,
                    events: vec![],
                },
                _ => Frame::Player {
                    tick,
                    ordinal,
                    player: e.player,
                    events: vec![],
                },
            };
            if frames.last().is_none_or(|last| last.tag() != frame.tag()) {
                frames.push(frame);
            }
            match frames.last_mut().expect("frame for event") {
                Frame::Arguments { events, .. }
                | Frame::Messages { events, .. }
                | Frame::Player { events, .. } => events.push(e.clone()),
            }
        }
        if fault!(self, ReorderRecording) {
            frames.sort_by_key(Frame::tag);
            for (i, f) in frames.iter_mut().enumerate() {
                match f {
                    Frame::Arguments { ordinal, .. }
                    | Frame::Messages { ordinal, .. }
                    | Frame::Player { ordinal, .. } => *ordinal = i as u64,
                }
            }
        }
        let growth = self.grow((tick, self.chain, self.len), frames, sim)?;
        self.admit(&growth)?;
        self.keep(growth);
        if sim.confirmed_through().is_some_and(|t| t >= tick) {
            sim.release_inputs(tick);
        }
        self.seen = sim.input_cursor();
        Ok(())
    }
    /// What the tick after `at` (the recording's end, its chain and its length) adds, given
    /// its frames and the state after it; nothing is kept.
    pub(crate) fn grow(
        &self,
        at: (Tick, u64, usize),
        mut frames: Vec<Frame>,
        state: &Sim,
    ) -> Result<Growth, Error> {
        let (tick, chain, len) = at;
        if state.tick().0.checked_sub(1) != Some(tick.0) {
            return Err(refusal::one_tick());
        }
        if fault!(self, DropArguments) {
            frames.retain(|f| !matches!(f, Frame::Arguments { .. }));
        }
        if fault!(self, DropMessages) {
            frames.retain(|f| !matches!(f, Frame::Messages { .. }));
        }
        if fault!(self, QueueAtTarget) {
            frames.retain(|f| f.events().iter().all(|e| e.at == tick));
        }
        let start = self.capsule.header.start_tick.0;
        let interval = (state.tick().0 - start).is_multiple_of(self.capsule.header.hash_every);
        let mut r = Record {
            tick,
            frames,
            hash: interval.then(|| state.hash()),
            emitted: interval.then(|| state.emitted_digest()),
            chain: 0,
        };
        let chain = r.chained(chain);
        if interval {
            r.chain = chain;
        }
        let kept = interval || !r.frames.is_empty() || fault!(self, DenseTicks);
        // A record is its tick, its frames, and at a boundary its hash, digest and chain.
        let frames = r
            .frames
            .iter()
            .map(|f| part(f.bytes().len()))
            .sum::<usize>();
        let record = part(8) + frames + if interval { 3 * part(8) } else { 0 };
        let spacing = self.capsule.header.checkpoint_every;
        let spacing = if fault!(self, AlwaysCheckpoint) {
            64
        } else {
            spacing
        };
        let save = (spacing > 0 && (state.tick().0 - start).is_multiple_of(spacing))
            .then(|| (state.tick(), state.save()));
        let len =
            len + if kept { record } else { 0 } + save.as_ref().map_or(0, |s| part(s.1.len()));
        Ok(Growth {
            record: kept.then_some(r),
            save,
            end: state.tick(),
            chain,
            len,
        })
    }
    /// Refuses a growth that carries the capsule over its byte limit, and every growth
    /// after it.
    pub(crate) fn admit(&mut self, growth: &Growth) -> Result<(), Error> {
        #[cfg(debug_assertions)]
        if self.unaccounted {
            return Ok(());
        }
        if growth.len > MAX_CAPSULE_BYTES {
            let tick = growth.end.0 - 1;
            let e = refusal::recording_full(tick, growth.len, MAX_CAPSULE_BYTES);
            self.full = Some(e.clone());
            return Err(e);
        }
        Ok(())
    }
    /// Keeps a growth `admit` accepted.
    pub(crate) fn keep(&mut self, growth: Growth) {
        self.capsule.records.extend(growth.record);
        self.capsule.checkpoints.extend(growth.save);
        self.capsule.header.end_tick = growth.end;
        (self.chain, self.len) = (growth.chain, growth.len);
    }
    /// Enables optional saves at this spacing; zero disables them (the default).
    pub fn checkpoints_every(&mut self, ticks: u64) {
        assert!(
            ticks == 0 || ticks.is_multiple_of(self.capsule.header.hash_every),
            "checkpoint spacing must be a multiple of the hash interval"
        );
        self.capsule.header.checkpoint_every = ticks;
    }
    pub fn finish(self) -> Capsule {
        self.capsule
    }
}

pub(crate) fn validate_content<'a>(
    events: impl Iterator<Item = &'a exact_game_core::InputEvent>,
    _seed: bool,
) -> Result<(), Error> {
    #[cfg(all(test, debug_assertions))]
    if _seed {
        return Ok(());
    }
    for e in events {
        if matches!(e.kind, exact_game_core::InputKind::Content { .. }) {
            return Err(refusal::content_edit());
        }
    }
    Ok(())
}

#[cfg(test)]
mod content_tests {
    use super::*;
    use exact_game_core::*;
    #[derive(Clone, Copy, Data)]
    struct Blob(u64);
    components! { resources: [Blob] }
    struct Test;
    impl Game for Test {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
                .list(list())
                .supplied::<Blob>(|b, _| Ok(b))
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    fn refused(seed: bool) -> bool {
        let source = Content::default();
        let a = source.add(data::encode(&Blob(1)));
        let b = source.add(data::encode(&Blob(2)));
        let mut sim =
            Sim::new_with::<Test>((), 0, Identity::default(), &source, &[(Blob::ID, a)]).unwrap();
        let mut recorder = Recorder::start(&sim, 1).unwrap();
        sim.input(InputEvent {
            at: Tick(5),
            player: Player(0),
            kind: InputKind::Content {
                resource: Blob::ID,
                digest: b,
            },
        })
        .unwrap();
        sim.step(1);
        recorder.observe_content(&sim, seed).is_err_and(|e| e.to_string() == "this build records no content edit; record with a build that has the capsule's content parts")
    }
    #[test]
    fn recording_a_content_enqueue_is_refused() {
        assert!(refused(false));
    }
    #[cfg(debug_assertions)]
    #[test]
    fn seeded_recording_a_content_enqueue_is_caught() {
        assert!(!refused(true));
    }
}
