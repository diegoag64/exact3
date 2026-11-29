use crate::{
    capsule::{schema, shapes},
    codec::{MAGIC, MAX_CAPSULE_BYTES},
    fault, refusal,
    rule::{Policy, Rule},
    Capsule, Error, Frame, Header, Record,
};
use exact_game_core::{InputEvent, InputRecording, Lifetime, Sim, Tick};

/// The ticks between a policy's hashes ([`Recorder::under`]).
pub const POLICY_HASH_EVERY: u64 = 64;

/// The bytes a part with this payload takes in a capsule: its tag, its flag, its length.
pub(crate) const fn part(payload: usize) -> usize {
    7 + payload
}

/// One confirmed tick's growth of a recording, made and measured before it is kept.
pub(crate) struct Growth {
    pub(crate) record: Option<Record>,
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
    /// The bytes the capsule `finish` exports encodes to.
    pub(crate) len: usize,
    /// The refusal of the tick that would have carried the capsule over its limit, or of an
    /// event the rule refused once queued.
    pub(crate) full: Option<Error>,
    /// Events taken from the world's queue and not yet recorded, each with its enqueue tick.
    pub(crate) queued: Vec<(Tick, InputEvent)>,
    /// The rule a host records under; none for [`Recorder::start`].
    pub(crate) rule: Option<Box<Rule>>,
    /// Hashes taken, and the bytes of rows they encoded (counted in development builds).
    pub(crate) work: [u64; 2],
    /// The recording's identity and log, retained while detached.
    recording: Option<InputRecording>,
    lifetime: Lifetime,
    /// The most bytes a capsule it exports may encode to: [`MAX_CAPSULE_BYTES`].
    pub(crate) limit: usize,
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
        sim.check_capsule_inputs()
            .map_err(|e| Error(crate::cause::refused(e)))?;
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
            crashed: false,
            pending: vec![],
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
            queued: vec![],
            rule: None,
            work: [0; 2],
            recording: Some(
                sim.record_capsule_inputs()
                    .map_err(|e| Error(crate::cause::refused(e)))?,
            ),
            lifetime: sim.lifetime().clone(),
            limit: MAX_CAPSULE_BYTES,
            #[cfg(debug_assertions)]
            unaccounted: false,
            #[cfg(test)]
            fault: crate::Fault::None,
        })
    }
    /// Starts a recording under `policy`, hashed each [`POLICY_HASH_EVERY`] ticks. A host
    /// records through it a tick a call: each event through [`Recorder::input`], then
    /// [`Recorder::before`] and [`Recorder::observe`] around each tick. A claim refuses a
    /// world past tick zero, or one that holds or queues input (E0511).
    ///
    /// # Panics
    /// Where a rolling spacing is not a nonzero multiple of [`POLICY_HASH_EVERY`].
    pub fn under(sim: &Sim, policy: Policy) -> Result<Self, Error> {
        let mut recorder = Self::start(sim, POLICY_HASH_EVERY)?;
        if let Policy::Rolling { every } = policy {
            assert!(
                every > 0 && every.is_multiple_of(POLICY_HASH_EVERY),
                "a rolling recording saves each nonzero multiple of 64 ticks"
            );
        }
        let save = recorder
            .capsule
            .starting_save
            .as_deref()
            .expect("a start's save");
        let shape = Sim::inspect(save).expect("a save").description.arguments;
        if let Policy::Claim { .. } = policy {
            if sim.tick() != Tick(0) || !sim.holding().is_empty() {
                return Err(refusal::claim_start());
            }
            recorder.len -= part(save.len());
            recorder.capsule.starting_save = None;
        }
        let args = recorder.capsule.header.initial_arguments.clone();
        recorder.rule = Some(Box::new(Rule::new(policy, args, shape)));
        Ok(recorder)
    }
    /// The capsule of a world whose tick panicked: what is recorded, and the events taken
    /// for the tick that panicked ([`Recorder::before`]), which a replay plays past its end
    /// (`Replay::step_pending`). It reads nothing of the world. Refuses a capsule over
    /// [`MAX_CAPSULE_BYTES`] (E0900).
    pub fn crashed(&self) -> Result<Capsule, Error> {
        self.measured(self.cut())
    }
    /// The capsule `crashed` exports, unmeasured.
    pub(crate) fn cut(&self) -> Capsule {
        let mut capsule = self.capsule.clone();
        capsule.crashed = true;
        capsule.pending = self.queued.iter().map(|(_, e)| e.clone()).collect();
        capsule
    }
    /// `capsule`, refused where it would encode to more than the limit (E0900): nothing is
    /// exported that a reader refuses.
    pub(crate) fn measured(&self, capsule: Capsule) -> Result<Capsule, Error> {
        self.measure(&capsule).map(|()| capsule)
    }
    /// Refuses a capsule that would encode to more than the limit (E0900).
    fn measure(&self, capsule: &Capsule) -> Result<(), Error> {
        let parts = capsule
            .parts()
            .iter()
            .map(|p| part(p.bytes.len()))
            .sum::<usize>();
        let len = MAGIC.len() + parts + part(8);
        match len > self.limit && !fault!(self, ExportUnmeasured) {
            true => Err(refusal::capsule_size(len, self.limit)),
            false => Ok(()),
        }
    }
    /// Stops recording and releases the world's input log, so another recorder may take
    /// it. Given the world, it first takes what the log holds past what it has seen into
    /// the events it records at the next tick, which an `attach` keeps; given none (a
    /// poisoned world's), it reads nothing. A detached recorder refuses to record (E0514),
    /// and exports what it holds.
    pub fn detach(&mut self, sim: Option<&Sim>) {
        if let Some(sim) = sim.filter(|_| {
            self.recording
                .as_ref()
                .is_some_and(InputRecording::is_attached)
        }) {
            if let Err(e) = self.take(sim) {
                self.full.get_or_insert(e);
            }
        }
        match sim {
            Some(_) => {
                if let Some(recording) = &mut self.recording {
                    recording.detach();
                }
            }
            None => self.recording = None,
        }
    }
    /// Resumes the same recording and input log after a detach; refuses a world of
    /// another history (E0960).
    pub fn attach(&mut self, sim: &Sim) -> Result<(), Error> {
        sim.check_capsule_inputs()
            .map_err(|e| Error(crate::cause::refused(e)))?;
        if *sim.lifetime() != self.lifetime {
            return Err(refusal::recorder_history());
        }
        match &mut self.recording {
            Some(recording) => recording.attach(),
            None => {
                self.recording = Some(
                    sim.record_capsule_inputs()
                        .map_err(|e| Error(crate::cause::refused(e)))?,
                );
                self.seen = sim.input_cursor();
            }
        }
        Ok(())
    }
    /// Refuses a recorder that is full or detached.
    pub(crate) fn recording(&self) -> Result<(), Error> {
        match (
            &self.full,
            self.recording
                .as_ref()
                .is_some_and(InputRecording::is_attached),
        ) {
            (Some(e), _) => Err(e.clone()),
            (None, false) => Err(refusal::detached()),
            (None, true) => Ok(()),
        }
    }
    /// Hashes taken, and the bytes of rows they encoded: the rows written since the last
    /// (development builds; zero in a release).
    pub fn hash_work(&self) -> [u64; 2] {
        self.work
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
        self.recording()?;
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
        self.take(sim)?;
        let any = fault!(self, ClaimAnyArguments);
        for (queued, e) in std::mem::take(&mut self.queued) {
            if queued != tick {
                return Err(refusal::skipped_tick());
            }
            if let Some(rule) = &mut self.rule {
                rule.check(&e, tick.0, true, any)
                    .inspect_err(|e| self.full = Some(e.clone()))?;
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
        let hashed = sim.counters().bytes_hashed();
        let growth = self.grow((tick, self.chain, self.len), frames, sim)?;
        if growth.record.as_ref().is_some_and(|r| r.hash.is_some()) {
            let bytes = sim.counters().bytes_hashed().wrapping_sub(hashed);
            self.work = [self.work[0] + 1, self.work[1] + bytes];
        }
        self.admit(&growth)?;
        self.keep(growth);
        if sim.confirmed_through().is_some_and(|t| t >= tick) {
            sim.release_inputs(tick);
        }
        self.seen = sim.input_cursor();
        self.roll(sim);
        Ok(())
    }
    /// A rolling recording's saves: at each of its spacings, the newer save becomes the
    /// start and its frames the only ones kept, and the world's save the newer.
    fn roll(&mut self, sim: &Sim) {
        let Some(rule) = self.rule.as_mut() else {
            return;
        };
        let Policy::Rolling { every } = rule.policy else {
            return;
        };
        let start = self.capsule.header.start_tick;
        if sim.tick() == start || !(sim.tick().0 - start.0).is_multiple_of(every) {
            return;
        }
        if let Some((tick, save)) = rule.newer.replace((sim.tick(), sim.save())) {
            let c = &mut self.capsule;
            c.records.retain(|r| r.tick >= tick);
            if !fault!(self, RollingKeepsCheckpoints) {
                c.checkpoints.retain(|(at, _)| *at > tick);
            }
            c.header.start_tick = tick;
            c.header.initial_arguments = Sim::inspect(&save).expect("a save").arguments;
            c.starting_save = Some(save);
            if !fault!(self, RollingKeepsChain) {
                self.chain = c.rechain();
            }
            let parts = c.parts().iter().map(|p| part(p.bytes.len())).sum::<usize>();
            self.len = MAGIC.len() + parts + part(8);
        }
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
        let hash = || match fault!(self, HashUncached) {
            true => state.hash_uncached(),
            false => state.hash(),
        };
        let mut r = Record {
            tick,
            frames,
            hash: interval.then(hash),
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
        // A history's archive is bounded in memory by its spill; a capsule cut from it is
        // measured when it is made.
        if self
            .rule
            .as_ref()
            .is_some_and(|r| r.policy == Policy::History)
        {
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
    /// The capsule recorded. Refuses one over [`MAX_CAPSULE_BYTES`] (E0900), which a
    /// recording under [`Policy::History`] can grow past: nothing is exported that a reader
    /// refuses.
    pub fn finish(self) -> Result<Capsule, Error> {
        self.measure(&self.capsule)?;
        Ok(self.capsule)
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
