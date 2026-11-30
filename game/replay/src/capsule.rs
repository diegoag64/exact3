use crate::refusal;
use exact_game_core::{Description, Identity, InputEvent, Player, Tick};
use exact_game_data::refusal::{Fragment, Refusal};
use exact_game_data::{Data, Hasher, Writer};
use std::fmt;

/// A refusal, naming the tick or part that needs correcting: a code and plain arguments
/// (`refusal.rs`), whose sentence a development build carries and a delivery's table holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub(crate) Fragment);
impl Error {
    /// The refusal's code, `E09xx`, or a nested refusal's own where the replay passes one on.
    pub fn code(&self) -> &'static str {
        self.0.data.code
    }
    /// The code and plain arguments a host formats with the table beside a delivery.
    pub fn refusal(&self) -> &Refusal {
        &self.0.data
    }
    /// The refusal as a piece of another, which carries it nested.
    pub fn into_fragment(self) -> Fragment {
        self.0
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        return fmt::Display::fmt(&self.0, f);
        #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
        f.write_str(self.0.data.code)
    }
}
impl std::error::Error for Error {}

/// One sender's indivisible input, identified by enqueue tick and ordinal.
/// Event order and repeated occurrences are significant; target ticks may be later.
#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    Arguments {
        tick: Tick,
        ordinal: u64,
        events: Vec<InputEvent>,
    },
    Messages {
        tick: Tick,
        ordinal: u64,
        events: Vec<InputEvent>,
    },
    Player {
        tick: Tick,
        ordinal: u64,
        player: Player,
        events: Vec<InputEvent>,
    },
}
#[derive(Clone, exact_game_core::Data)]
pub(crate) struct FrameData(pub u64, #[data(owned)] pub Vec<InputEvent>);
impl Frame {
    pub fn tick(&self) -> Tick {
        match self {
            Self::Arguments { tick, .. }
            | Self::Messages { tick, .. }
            | Self::Player { tick, .. } => *tick,
        }
    }
    /// Position in the host's queue for this tick, shared across frame kinds.
    pub fn ordinal(&self) -> u64 {
        match self {
            Self::Arguments { ordinal, .. }
            | Self::Messages { ordinal, .. }
            | Self::Player { ordinal, .. } => *ordinal,
        }
    }
    pub fn events(&self) -> &[InputEvent] {
        match self {
            Self::Arguments { events, .. }
            | Self::Messages { events, .. }
            | Self::Player { events, .. } => events,
        }
    }
    pub(crate) fn tag(&self) -> u16 {
        match self {
            Self::Arguments { .. } => 21,
            Self::Messages { .. } => 22,
            Self::Player { player, .. } => 256 + u16::from(player.0),
        }
    }
    /// The frame's kind, as a refusal names it.
    pub(crate) fn name(&self) -> Fragment {
        match self {
            Self::Arguments { .. } => refusal::frame_arguments().0,
            Self::Messages { .. } => refusal::frame_messages().0,
            Self::Player { player, .. } => refusal::frame_player(player.0).0,
        }
    }
    pub(crate) fn bytes(&self) -> Vec<u8> {
        exact_game_data::encode(&FrameData(self.ordinal(), self.events().to_vec()))
    }
    pub(crate) fn validate(&self) -> Result<(), Error> {
        if self.events().is_empty() {
            return Err(refusal::empty_frame(self.name()));
        }
        for e in self.events() {
            let valid = crate::events::category(e) == self.tag();
            if !valid || e.at < self.tick() {
                return Err(refusal::invalid_frame(self.name(), self.tick().0));
            }
        }
        Ok(())
    }
}

/// The longest interval between recorded hashes a capsule may declare. A decode folds the
/// ticks between two boundaries, so this bounds its work by its bytes.
pub const HASH_INTERVAL_CEILING: u64 = 64;
/// The build and codec contract; each field is a separate capsule part.
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub identity: Identity,
    pub schema: Vec<u8>,
    pub input_shapes: Vec<u8>,
    pub tick_rate: u32,
    pub seed: u64,
    pub chance: u64,
    pub initial_arguments: Vec<u8>,
    pub start_tick: Tick,
    pub end_tick: Tick,
    pub hash_every: u64,
    pub checkpoint_every: u64,
    pub chain_version: u64,
}
pub(crate) fn schema(d: &Description) -> Vec<u8> {
    let mut w = Writer::new();
    d.arguments.encode(&mut w);
    for entries in [&d.columns, &d.resources] {
        w.len(entries.len());
        for (id, shape) in entries {
            w.u64(*id);
            shape.encode(&mut w);
        }
    }
    if !d.content.is_empty() {
        w.len(d.content.len());
        d.content.iter().for_each(|id| w.u64(*id));
    }
    w.into_bytes()
}
pub(crate) fn shapes(d: &Description) -> Vec<u8> {
    crate::events::metadata(&d.input_shapes)
}
pub(crate) fn digest(bytes: &[u8]) -> u64 {
    let mut h = Hasher::new();
    h.bytes(bytes);
    h.finish()
}

/// A nonempty enqueue tick or an interval boundary with its cumulative digest.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub tick: Tick,
    pub frames: Vec<Frame>,
    pub hash: Option<u64>,
    pub emitted: Option<u64>,
    pub chain: u64,
}
impl Record {
    pub(crate) fn chained(&self, previous: u64) -> u64 {
        let mut w = Writer::new();
        self.tick.encode(&mut w);
        for frame in &self.frames {
            w.u16(frame.tag());
            w.bytes(&frame.bytes());
        }
        let mut h = Hasher::new();
        h.u64(previous);
        h.u64(digest(w.as_bytes()));
        w.clear();
        self.hash.encode(&mut w);
        self.emitted.encode(&mut w);
        h.bytes(w.as_bytes());
        h.finish()
    }
}

/// A portable confirmed history. Saved checkpoints are optional acceleration parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Capsule {
    #[cfg(test)]
    pub(crate) fault: crate::Fault,
    pub(crate) header: Header,
    pub(crate) starting_save: Option<Vec<u8>>,
    pub(crate) records: Vec<Record>,
    /// Saved checkpoints in tick order, each once.
    pub(crate) checkpoints: Vec<(Tick, Vec<u8>)>,
    pub(crate) original: Option<Vec<u8>>,
    /// Whether the end tick panicked (`Recorder::crashed`): a required part, so a reader
    /// that does not know it refuses the capsule rather than play it as a clean one.
    pub(crate) crashed: bool,
    /// Events queued for the end tick, which did not finish: a panic's. An optional part.
    pub(crate) pending: Vec<InputEvent>,
}
impl Capsule {
    pub fn header(&self) -> &Header {
        &self.header
    }
    pub fn records(&self) -> &[Record] {
        &self.records
    }
    pub fn end_tick(&self) -> Tick {
        self.header.end_tick
    }
    /// The events queued for the end tick of a run whose tick there panicked.
    pub fn pending(&self) -> &[InputEvent] {
        &self.pending
    }
    /// Whether the run's tick at its end panicked.
    pub fn crashed(&self) -> bool {
        self.crashed
    }
    pub(crate) fn record(&self, tick: Tick) -> Record {
        self.records
            .binary_search_by_key(&tick, |r| r.tick)
            .ok()
            .map(|i| self.records[i].clone())
            .unwrap_or(Record {
                tick,
                frames: vec![],
                hash: None,
                emitted: None,
                chain: 0,
            })
    }
    pub(crate) fn validate(&self, _options: &crate::codec::CodecOptions) -> Result<(), Error> {
        for event in self.pending.iter().chain(
            self.records
                .iter()
                .flat_map(|r| r.frames.iter().flat_map(Frame::events)),
        ) {
            exact_game_core::development::capsule_input(event).map_err(Error)?;
        }
        for save in self
            .starting_save
            .iter()
            .chain(self.checkpoints.iter().map(|(_, save)| save))
        {
            exact_game_core::Sim::inspect_capsule(save)
                .map_err(|e| Error(crate::cause::load(e)))?;
        }
        let h = &self.header;
        if h.hash_every == 0 || h.end_tick < h.start_tick {
            return Err(refusal::tick_range());
        }
        // A gap between boundaries is folded tick by tick, so the interval is capped before
        // any fold: with one boundary each interval, the folds of a decode are then fewer
        // than the ceiling times one more than the boundaries its bytes hold.
        #[cfg(test)]
        let bounded = !matches!(_options.fault, crate::Fault::IgnoreFoldBound);
        #[cfg(not(test))]
        let bounded = true;
        if bounded && h.hash_every > HASH_INTERVAL_CEILING {
            return Err(refusal::hash_ceiling());
        }
        if self.records.windows(2).any(|p| p[0].tick >= p[1].tick) {
            return Err(refusal::tick_order());
        }
        let mut anchors = 0;
        for r in &self.records {
            if r.tick < h.start_tick
                || r.tick >= h.end_tick
                || r.frames
                    .windows(2)
                    .any(|p| p[0].ordinal() >= p[1].ordinal())
            {
                return Err(refusal::frame_order());
            }
            for f in &r.frames {
                f.validate()?;
                if f.tick() != r.tick {
                    return Err(refusal::frame_tick());
                }
            }
            let interval = (r.tick.0 - h.start_tick.0 + 1).is_multiple_of(h.hash_every);
            if r.hash.is_some() != interval
                || r.emitted.is_some() != interval
                || (!interval && (r.frames.is_empty() || r.chain != 0))
            {
                return Err(refusal::interval_facts());
            }
            anchors += u64::from(interval);
        }
        if self.pending.iter().any(|e| e.at < h.end_tick) {
            return Err(refusal::frame_order());
        }
        if anchors != (h.end_tick.0 - h.start_tick.0) / h.hash_every {
            return Err(refusal::missing_boundary());
        }
        let mut chain = 0;
        for tick in h.start_tick.0..h.end_tick.0 {
            let r = self.record(Tick(tick));
            chain = r.chained(chain);
            #[cfg(test)]
            if let Some(folds) = &_options.folds {
                let count = folds.get() + 1;
                folds.set(count);
                if _options.stop_after_folds == Some(count) {
                    return Err(refusal::fold_stopped());
                }
            }
            if r.hash.is_some() && r.chain != chain {
                return Err(refusal::chain_differs());
            }
        }
        crate::events::validate(
            &h.input_shapes,
            self.records
                .iter()
                .flat_map(|r| &r.frames)
                .flat_map(Frame::events),
        )?;
        Ok(())
    }
    /// Writes each boundary's chain again from the start, and returns the last.
    pub(crate) fn rechain(&mut self) -> u64 {
        self.original = None;
        let mut chain = 0;
        for tick in self.header.start_tick.0..self.header.end_tick.0 {
            chain = self.record(Tick(tick)).chained(chain);
            if let Ok(i) = self.records.binary_search_by_key(&Tick(tick), |r| r.tick) {
                self.records[i].chain = if self.records[i].hash.is_some() {
                    chain
                } else {
                    0
                };
            }
        }
        chain
    }
}
