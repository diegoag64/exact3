use exact_game_audio::{encode, Audio, AudioKind, Commands, Ledger, Stream};
use exact_game_core::{Revision, Sim, Tick};
use exact_game_session::{Entry, Reader, Unread};

/// One sounding session's producer.
pub struct Sound {
    reader: Reader,
    sounds: Vec<u8>,
    rate: u32,
    /// The next take begins a history: the output opened, or the world is another's.
    begin: bool,
    stream: Option<Stream>,
    /// The session's history the stream plays.
    history: Option<u64>,
    serial: u64,
    revision: Revision,
    /// The last batch's bytes; empty while the output is closed.
    pub output: Vec<u8>,
    /// Plays sent in this history; the history; plays dropped, the output closed or
    /// their world replaced; whether the world was paused at the last take; plays of
    /// this history the ledger counts and does not hold; deliveries lost, unread.
    pub counts: [u64; 6],
    /// The plays sent in this history, by key.
    pub ledger: Ledger,
}

impl Sound {
    /// A producer for `audio`, reading the session's deliveries as `reader`.
    pub fn new(audio: &Audio, reader: Reader) -> Sound {
        Sound {
            reader,
            sounds: audio.encode(),
            rate: 0,
            begin: false,
            stream: None,
            history: None,
            serial: 0,
            revision: Revision(0),
            output: vec![],
            counts: [0; 6],
            ledger: Ledger::new(),
        }
    }

    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    /// The game's sounds as bytes, for the mixer module.
    pub fn sounds(&mut self) {
        self.output.clone_from(&self.sounds);
    }

    /// Opens the output at a sample rate: a new history from the last tick run.
    pub fn open(&mut self, rate: u32) {
        (self.rate, self.begin) = (rate, true);
    }

    pub fn close(&mut self) {
        (self.rate, self.stream) = (0, None);
    }

    /// Reads what it has not of the session's deliveries, and what presents changed
    /// since the last take: the next batch, in `output`.
    pub fn take(&mut self, sim: &Sim, unread: Unread<'_>) {
        // A history the stream has not played, or deliveries lost: what plays is restated.
        self.begin |= self.history != Some(unread.history) || unread.lost > 0;
        (self.history, self.counts[5]) = (Some(unread.history), self.counts[5] + unread.lost);
        if std::mem::take(&mut self.begin) && self.rate > 0 {
            let (last, hz) = (Tick(sim.tick().0.saturating_sub(1)), sim.world().hz());
            (self.counts[0], self.counts[1]) = (0, self.counts[1] + 1);
            self.stream = Some(Stream::begin(self.counts[1], last, self.rate, hz));
            (self.serial, self.revision) = (0, Revision(0));
            self.ledger.clear();
        }
        let of = |now: bool| {
            let outs = unread.entries.iter().filter_map(move |e| match e {
                Entry::Out { history, out } if (*history == unread.history) == now => Some(out),
                _ => None,
            });
            Commands::from_delivery(outs)
        };
        let plays = of(true);
        self.counts[2] += of(false).len() as u64;
        self.counts[3] = sim.is_paused() as u64;
        let Some(stream) = self.stream.as_mut() else {
            self.counts[2] += plays.len() as u64;
            self.output.clear();
            return;
        };
        for play in &plays {
            if let AudioKind::Play { key, .. } = play.kind {
                self.counts[0] += 1;
                self.ledger.push(key);
            }
        }
        let read = sim.world();
        let mut made = Commands::from_looks(sim.looks(), self.serial, &read);
        made.extend(Commands::from_poses(
            sim.looks(),
            self.revision,
            &read,
            stream.placed(),
        ));
        (self.serial, self.revision) = (sim.looks().serial(), read.revision());
        self.counts[4] = self.ledger.beyond();
        made.extend(plays);
        self.output = encode(&stream.batch(made));
    }
}
