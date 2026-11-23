//! A sounding game's part of the web shell (LLP 1183.000 F2, F8): the producer's side
//! of the stream its worker posts to the mixer on the audio thread.
//!
//! The session is the host and delivers; this is one reader of its deliveries, which
//! takes each play once, by key, and drops (counting them) the plays of a history a
//! load replaced before it read them, and counts the deliveries it lost. What `present` declares as
//! continuing starts when its key appears and stops when it goes. Until the output
//! opens (a page's first gesture) a play is dropped, and counted. Opening, a load
//! and an opened checkpoint each begin a new history of the stream, which restates
//! every voice declared then; a load resumes no cue, since a delivered cue is not in
//! a save. A game that makes no sound invokes no [`export!`] and links none of this.
#![forbid(unsafe_code)]
use exact_game_audio::{encode, Audio, AudioKind, Commands, Ledger, Stream};
use exact_game_core::{Revision, Sim, Tick};
use exact_game_web::{Entry, Reader, Session, Unread};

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

    /// Takes the session's deliveries as its reader: the session's code, its refusal
    /// in the session's message.
    pub fn take_from(&mut self, session: &mut Session) -> u32 {
        let reader = self.reader.clone();
        session.take(&reader, &mut |w, u| self.take(w, u))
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

/// Defines plain shells, one a line.
#[doc(hidden)]
#[macro_export]
macro_rules! sound_calls {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $out:ty = $body:expr;)*) => {$(
        #[no_mangle]
        pub extern "C" fn $name($($arg: $ty),*) -> $out { $body }
    )*};
}

/// Exports a sounding game's part of the shell, beside [`exact_game_web::export!`],
/// for the sounds `$sounds` makes. `sound_new` is null before the world is made;
/// `sound_take` leaves the next batch in `sound_output` (empty while closed), and
/// returns the session's code, its refusal in the session's message; the ledger's
/// keys are `sound_keys`.
#[macro_export]
macro_rules! export {
    ($sounds:expr) => {
        use exact_game_web::Session as WebShell;
        use $crate::Sound as WebSound;
        $crate::sound_calls! {
            sound_new(s: &mut WebShell) -> *mut WebSound = match s.world() {
                Some(_) => Box::into_raw(Box::new(WebSound::new(&$sounds, s.reader()))),
                None => std::ptr::null_mut(),
            };
            sound_sounds(x: &mut WebSound) -> () = x.sounds();
            sound_open(x: &mut WebSound, rate: u32) -> () = x.open(rate);
            sound_close(x: &mut WebSound) -> () = x.close();
            sound_take(x: &mut WebSound, s: &mut WebShell) -> u32 = x.take_from(s);
            sound_output(x: &WebSound) -> *const u8 = x.output.as_ptr();
            sound_output_len(x: &WebSound) -> u32 = x.output.len() as u32;
            sound_count(x: &WebSound, i: u32) -> u64 = x.counts.get(i as usize).map_or(u64::MAX, |c| *c);
            sound_keys(x: &mut WebSound) -> *const u64 = x.ledger.words().as_ptr();
            sound_keys_len(x: &WebSound) -> u32 = 5 * x.ledger.keys().len() as u32;
        }
    };
}

/// Exports a test's rollback, on the session, for a check build alone: a delivery that
/// held confirmation would deliver nothing more.
#[macro_export]
macro_rules! rollback {
    () => {
        $crate::sound_calls! {
            sound_hold(s: &mut exact_game_web::Session) -> u32 = s.hold();
            sound_rewind(s: &mut exact_game_web::Session) -> u32 = s.rewind();
            sound_confirm(s: &mut exact_game_web::Session) -> u32 = s.confirm();
        }
    };
}
