use exact_game_core::{Description, Identity, InputEvent, Player, Tick};
use exact_game_data::{Data, Hasher, Writer};
use std::{collections::BTreeMap, fmt};

/// A refusal with the tick or part that needs correcting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
pub(crate) fn error(e: impl fmt::Display) -> Error {
    Error(e.to_string())
}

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
    pub(crate) fn name(&self) -> String {
        match self {
            Self::Arguments { .. } => "arguments".into(),
            Self::Messages { .. } => "messages".into(),
            Self::Player { player, .. } => format!("player {}", player.0),
        }
    }
    pub(crate) fn bytes(&self) -> Vec<u8> {
        exact_game_data::encode(&FrameData(self.ordinal(), self.events().to_vec()))
    }
    pub(crate) fn validate(&self) -> Result<(), Error> {
        if self.events().is_empty() {
            return Err(error(format!(
                "empty {} frame; omit it until it contains admitted events",
                self.name()
            )));
        }
        for e in self.events() {
            let valid = crate::events::category(e) == self.tag();
            if !valid || e.at < self.tick() {
                return Err(error(format!(
                    "invalid {} frame at tick {}; correct its kind, player and target tick",
                    self.name(),
                    self.tick().0
                )));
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
    let mut w = Writer::new();
    d.input_shapes.encode(&mut w);
    crate::events::names(&d.input_shapes, &mut w);
    w.into_bytes()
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
    pub(crate) checkpoints: BTreeMap<Tick, Vec<u8>>,
    pub(crate) original: Option<Vec<u8>>,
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
        let h = &self.header;
        if h.hash_every == 0 || h.end_tick < h.start_tick {
            return Err(error(
                "invalid tick range or interval; supply confirmed ticks",
            ));
        }
        // A gap between boundaries is folded tick by tick, so the interval is capped before
        // any fold: with one boundary each interval, the folds of a decode are then fewer
        // than the ceiling times one more than the boundaries its bytes hold.
        #[cfg(test)]
        let bounded = !matches!(_options.fault, crate::Fault::IgnoreFoldBound);
        #[cfg(not(test))]
        let bounded = true;
        if bounded && h.hash_every > HASH_INTERVAL_CEILING {
            return Err(error(
                "hash interval is above the ceiling of 64 ticks; record with `hash_every` at most 64",
            ));
        }
        if self.records.windows(2).any(|p| p[0].tick >= p[1].tick) {
            return Err(error("tick records must be unique and ordered"));
        }
        let mut anchors = 0;
        for r in &self.records {
            if r.tick < h.start_tick
                || r.tick >= h.end_tick
                || r.frames
                    .windows(2)
                    .any(|p| p[0].ordinal() >= p[1].ordinal())
            {
                return Err(error("tick frames must be unique, in range and ordered"));
            }
            for f in &r.frames {
                f.validate()?;
                if f.tick() != r.tick {
                    return Err(error("frame enqueue tick differs from its record"));
                }
            }
            let interval = (r.tick.0 - h.start_tick.0 + 1).is_multiple_of(h.hash_every);
            if r.hash.is_some() != interval
                || r.emitted.is_some() != interval
                || (!interval && (r.frames.is_empty() || r.chain != 0))
            {
                return Err(error(
                    "missing or misplaced interval facts or empty tick record",
                ));
            }
            anchors += u64::from(interval);
        }
        if anchors != (h.end_tick.0 - h.start_tick.0) / h.hash_every {
            return Err(error("missing interval boundary"));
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
                    return Err(error("validation fold counter stopped the check"));
                }
            }
            if r.hash.is_some() && r.chain != chain {
                return Err(error(
                    "boundary chain differs; repair the recorded frames and checks",
                ));
            }
        }
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn rechain(&mut self) {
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
    }
}
