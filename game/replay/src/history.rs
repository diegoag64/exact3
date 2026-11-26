//! A bounded history of a running session (LLP 1183.008.000 W1, W3): a recording under the
//! `history` policy, its checkpoints in a keeper, and its input archive spilled to a sink.
use crate::{
    cause, fault, keeper::Keeper, refusal, rule::Policy, Capsule, Error, Frame, Record, Recorder,
};
use exact_game_core::data::{Data, Reader, Writer};
use exact_game_core::{Sim, Tick};

/// The most checkpoints a history keeps: one each [`crate::POLICY_HASH_EVERY`] ticks,
/// thinned by halves at this bound.
pub const HISTORY_CAP: usize = 256;
/// The bytes of input a history holds in memory before it spills them to its sink.
pub const SPILL_BYTES: usize = 1 << 20;
/// The bytes one checkpoint may hold alone (a capability's stated cost): past it a history
/// keeps its first checkpoint alone.
pub const CHECKPOINT_BYTES: u64 = 64 << 20;

/// Where a history's input archive goes past [`SPILL_BYTES`]: a native host gives a file,
/// a hostless test a vector. A page gives none, and its history refuses the spill (E0515).
pub trait Sink {
    /// Appends `bytes`. After an error the sink may hold any prefix of them, and the
    /// history writes to it no more.
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()>;
    /// Fills `out` from the bytes at offset `at`, and says how many it filled: a history
    /// refuses a read that fills less, and bytes that are not the ones it wrote (E0517).
    fn read(&mut self, at: u64, out: &mut [u8]) -> std::io::Result<usize>;
}

impl Sink for Vec<u8> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.extend_from_slice(bytes);
        Ok(())
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> std::io::Result<usize> {
        let at = usize::try_from(at).map_or(self.len(), |at| at.min(self.len()));
        let n = out.len().min(self.len() - at);
        out[..n].copy_from_slice(&self[at..at + n]);
        Ok(n)
    }
}

/// What a history holds, as far as it can be counted today.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub checkpoints: usize,
    /// Bytes of input records in memory.
    pub archive: usize,
    /// Bytes of input records in the sink.
    pub spilled: u64,
    /// Bytes of pages the world copied while a checkpoint shared them: each such page is
    /// held by a checkpoint and by nothing else of the world (development builds).
    pub copied: u64,
    /// Events and bytes of the input log the newest checkpoint holds, which checkpoints
    /// share (development builds).
    pub log: (usize, usize),
    /// The checkpoint that alone held more than [`CHECKPOINT_BYTES`], after which only the
    /// first is kept.
    pub over: Option<Tick>,
}

/// A recording under [`Policy::History`] with its checkpoints: one each 64 ticks, at most
/// [`HISTORY_CAP`], thinned by halves at the bound, and every frame, the archive past
/// [`SPILL_BYTES`] in a sink. A host records through it as through a [`Recorder`]: each
/// event through `input`, then `before` and `after` around each tick. After a panic in a
/// tick, `crashed` makes a capsule that replays to it.
pub struct History {
    pub(crate) recorder: Recorder,
    keeper: Keeper,
    sink: Option<Box<dyn Sink>>,
    /// Records in the sink: the tick each chunk begins at, its offset, its length and the
    /// digest of its bytes.
    chunks: Vec<(Tick, u64, u64, u64)>,
    held: Held,
    /// The world's copied bytes when the newest checkpoint was kept.
    copied_at: u64,
    /// The refusal of a spill, after which nothing more is recorded.
    failed: Option<Error>,
    pub(crate) limit: u64,
    #[cfg(test)]
    pub(crate) fault: crate::Fault,
}

impl History {
    /// Starts a history of `sim` from its state, spilling to `sink` (none on a page).
    pub fn start(sim: &mut Sim, sink: Option<Box<dyn Sink>>) -> Result<Self, Error> {
        let recorder = Recorder::under(sim, Policy::History)?;
        let spacing = crate::POLICY_HASH_EVERY;
        Ok(Self {
            keeper: Keeper::new(sim.tick(), sim.checkpoint(), spacing, HISTORY_CAP),
            recorder,
            sink,
            chunks: vec![],
            held: Held::default(),
            copied_at: sim.counters().bytes_copied(),
            failed: None,
            limit: CHECKPOINT_BYTES,
            #[cfg(test)]
            fault: crate::Fault::None,
        })
    }
    /// Admits a host's event under the recording rule ([`Recorder::input`]).
    pub fn input(
        &mut self,
        sim: &mut Sim,
        event: exact_game_core::InputEvent,
    ) -> Result<(), Error> {
        self.recorder.input(sim, event)
    }
    /// Before each tick ([`Recorder::before`]).
    pub fn before(&mut self, sim: &mut Sim) -> Result<(), Error> {
        self.recorder.before(sim)
    }
    /// Stops recording and releases the world's input log ([`Recorder::detach`]): what
    /// the history holds is kept, and exported as before.
    pub fn detach(&mut self, sim: Option<&Sim>) {
        self.recorder.detach(sim);
    }
    /// Records again after a detach ([`Recorder::attach`]).
    pub fn attach(&mut self, sim: &Sim) -> Result<(), Error> {
        self.recorder.attach(sim)
    }
    /// After each tick: records it, keeps a checkpoint on the spacing, and spills the
    /// archive past [`SPILL_BYTES`]. A spill refused is refused again at every tick after.
    pub fn after(&mut self, sim: &mut Sim) -> Result<(), Error> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        let kept = self.recorder.capsule.records.len();
        self.recorder.observe(sim)?;
        let added = &self.recorder.capsule.records[kept..];
        self.held.archive += added.iter().map(|r| encoded(r).len()).sum::<usize>();
        let tick = sim.tick();
        let due = self.keeper.due(tick) || fault!(self, CheckpointEachTick);
        if self.held.over.is_none() && due {
            let copied = sim.counters().bytes_copied();
            let alone = copied.saturating_sub(self.copied_at);
            (self.held.copied, self.copied_at) = (self.held.copied + alone, copied);
            if alone > self.limit {
                self.held.over = self.keeper.list.last().map(|c| c.0);
                self.keeper.list.truncate(1);
            } else if let Err(at) = self.keeper.find(tick) {
                self.keeper.thins = !fault!(self, NeverThin);
                self.keeper.keep(at, tick, sim.checkpoint());
                #[cfg(debug_assertions)]
                {
                    self.held.log = self.keeper.list[self.keeper.list.len() - 1]
                        .1
                        .input_log_usage();
                }
            }
        }
        match self.held.archive > SPILL_BYTES {
            true => self.spill(),
            false => Ok(()),
        }
    }

    /// Writes the records in memory to the sink as one chunk.
    fn spill(&mut self) -> Result<(), Error> {
        let Some(sink) = self.sink.as_mut() else {
            let e = refusal::spill_none(SPILL_BYTES);
            self.failed = Some(e.clone());
            return Err(e);
        };
        let records = &mut self.recorder.capsule.records;
        let mut w = Writer::new();
        w.len(records.len());
        records.iter().for_each(|r| w.bytes(&encoded(r)));
        let at = self.held.spilled;
        if sink.write(w.as_bytes()).is_err() && !fault!(self, SpillCountsFailed) {
            let e = refusal::spill_failed(at);
            self.failed = Some(e.clone());
            return Err(e);
        }
        let len = w.as_bytes().len() as u64;
        let digest = crate::capsule::digest(w.as_bytes());
        self.chunks.push((records[0].tick, at, len, digest));
        records.clear();
        self.held.spilled += len;
        self.held.archive = 0;
        Ok(())
    }

    /// The records from `from` to before `to`, read back from the sink where spilled.
    fn records(&mut self, from: Tick, to: Tick) -> Result<Vec<Record>, Error> {
        let mut out = vec![];
        let memory = &self.recorder.capsule.records;
        let ends = self.chunks.iter().skip(1).map(|c| c.0);
        let ends = ends.chain(memory.first().map(|r| r.tick).or(Some(Tick(u64::MAX))));
        for (&(begins, at, len, digest), ends) in self.chunks.iter().zip(ends) {
            if begins >= to || ends <= from {
                continue;
            }
            let mut bytes = vec![0; len as usize];
            let sink = self
                .sink
                .as_mut()
                .expect("a history that spilled has a sink");
            let read = sink.read(at, &mut bytes);
            if read.ok() != Some(bytes.len()) {
                return Err(refusal::sink_read(at));
            }
            let unchecked = fault!(self, SpillDigestUnchecked);
            if crate::capsule::digest(&bytes) != digest && !unchecked {
                return Err(refusal::sink_read(at));
            }
            out.extend(decoded(&bytes).map_err(|e| refusal::malformed(cause::decode(e)))?);
        }
        out.extend(memory.iter().cloned());
        out.retain(|r| r.tick >= from && r.tick < to);
        Ok(out)
    }

    /// The world at `tick` from the nearest checkpoint at or before it, and the ticks
    /// stepped to reach it: at most one spacing while every checkpoint is kept.
    pub fn at(&mut self, tick: Tick) -> Result<(Sim, u64), Error> {
        let start = self.keeper.list[0].0;
        if tick < start || tick > self.recorder.capsule.end_tick() {
            return Err(refusal::outside(tick.0));
        }
        let (from, checkpoint) = self.keeper.before(tick);
        let mut sim = checkpoint.open();
        let records = self.records(*from, tick)?;
        let steps = play(&mut sim, &records, tick)?;
        Ok((sim, steps))
    }

    /// Everything the history holds as one capsule from its start; refuses one over
    /// [`crate::MAX_CAPSULE_BYTES`] (E0900).
    pub fn capsule(&mut self) -> Result<Capsule, Error> {
        let mut capsule = self.recorder.capsule.clone();
        capsule.records = self.records(capsule.header.start_tick, capsule.end_tick())?;
        self.recorder.measured(capsule)
    }

    /// The capsule of a world whose tick panicked: from the last checkpoint kept, the last
    /// good one, as its starting save, to the last tick that finished, with the events
    /// queued for the tick that panicked. It reads nothing of the panicked world. Refuses
    /// one over [`crate::MAX_CAPSULE_BYTES`] (E0900).
    pub fn crashed(&mut self) -> Result<Capsule, Error> {
        let (from, checkpoint) = self.keeper.list.last().expect("a start's checkpoint");
        let (from, save) = (*from, checkpoint.open().save());
        let mut capsule = self.recorder.cut();
        if fault!(self, CrashDropsPending) {
            capsule.pending.clear();
        }
        capsule.records = self.records(from, capsule.end_tick())?;
        let h = &mut capsule.header;
        h.start_tick = from;
        h.initial_arguments = Sim::inspect(&save)
            .map_err(cause::load)
            .map_err(refusal::load)?
            .arguments;
        capsule.starting_save = Some(save);
        capsule.checkpoints.retain(|(at, _)| *at > from);
        capsule.rechain();
        self.recorder.measured(capsule)
    }

    /// What the history holds, as far as it can be counted today.
    pub fn held(&self) -> Held {
        Held {
            checkpoints: self.keeper.list.len(),
            ..self.held
        }
    }
    /// The ticks between kept checkpoints now.
    pub fn spacing(&self) -> u64 {
        self.keeper.spacing
    }
    /// The recorder's hashes and the bytes they encoded ([`Recorder::hash_work`]).
    pub fn hash_work(&self) -> [u64; 2] {
        self.recorder.hash_work()
    }
    /// The ticks of the checkpoints kept, in order.
    pub fn kept(&self) -> impl Iterator<Item = Tick> + '_ {
        self.keeper.list.iter().map(|c| c.0)
    }
}

/// Plays `records` from the world's tick to `to`; the ticks stepped. A tick pause holds
/// still is refused (E0993).
pub(crate) fn play(sim: &mut Sim, records: &[Record], to: Tick) -> Result<u64, Error> {
    let (mut steps, mut next) = (0, records.iter().peekable());
    while sim.tick() < to {
        if let Some(r) = next.next_if(|r| r.tick == sim.tick()) {
            for e in r.frames.iter().flat_map(Frame::events) {
                sim.input(e.clone()).map_err(cause::call)?;
            }
        }
        let tick = sim.tick();
        sim.step(1);
        if sim.tick() == tick {
            return Err(refusal::stalled(tick.0, to.0));
        }
        steps += 1;
    }
    Ok(steps)
}

/// A record as the archive holds it: its tick, its boundary facts and its frames.
fn encoded(r: &Record) -> Vec<u8> {
    let mut w = Writer::new();
    r.tick.encode(&mut w);
    r.hash.encode(&mut w);
    r.emitted.encode(&mut w);
    r.chain.encode(&mut w);
    w.len(r.frames.len());
    for f in &r.frames {
        w.u16(f.tag());
        w.bytes(&f.bytes());
    }
    w.into_bytes()
}

fn invalid(r: &Reader<'_>, what: &'static str) -> exact_game_core::data::DecodeError {
    let at = r.position();
    exact_game_core::data::DecodeError::Invalid { at, what }
}

/// A chunk's records, as [`encoded`] wrote each; refuses bytes left over in the chunk or
/// in any of its records or frames.
pub(crate) fn decoded(bytes: &[u8]) -> Result<Vec<Record>, exact_game_core::data::DecodeError> {
    let mut chunk = Reader::new(bytes);
    let mut out = vec![];
    for _ in 0..chunk.count()? {
        let mut r = Reader::new(chunk.bytes()?);
        let tick = Tick::decode(&mut r)?;
        let (hash, emitted) = (Option::decode(&mut r)?, Option::decode(&mut r)?);
        let chain = u64::decode(&mut r)?;
        let mut frames = vec![];
        for _ in 0..r.count()? {
            let tag = r.u16()?;
            let mut frame = Reader::new(r.bytes()?);
            let crate::capsule::FrameData(ordinal, events) = Data::decode(&mut frame)?;
            frame.finish()?;
            frames.push(match tag {
                21 => Frame::Arguments {
                    tick,
                    ordinal,
                    events,
                },
                22 => Frame::Messages {
                    tick,
                    ordinal,
                    events,
                },
                256..=511 => Frame::Player {
                    tick,
                    ordinal,
                    player: exact_game_core::Player((tag - 256) as u8),
                    events,
                },
                _ => return Err(invalid(&r, "a frame's tag")),
            });
        }
        r.finish()?;
        if out.last().is_some_and(|last: &Record| last.tick >= tick) {
            return Err(invalid(&chunk, "records in tick order"));
        }
        out.push(Record {
            tick,
            frames,
            hash,
            emitted,
            chain,
        });
    }
    chunk.finish()?;
    Ok(out)
}
