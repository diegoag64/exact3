//! The audio crate's refusals: one declaration gives each its code, its arguments
//! and its sentence. A refusal holds its arguments in place, each of fixed size (a
//! name is its id), so making one allocates nothing, on the audio thread or off it.
//! Its sentence is made when it is shown, in a build that shows sentences; a
//! delivery build carries the code and arguments alone, and the page reads the
//! sentence from the sidecar (LLP 1183 D12).
#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
use exact_game_core::data::refusal::raise_refusal;
use exact_game_core::data::refusal::{Argument, Refusal};

/// The arguments a refusal holds at most, and the bytes its receipt holds at most.
const ARGS: usize = 4;
pub const RECEIPT: usize = 256;

/// One argument, of fixed size; `Why` is the refusal a refusal nests, and `None`
/// follows the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arg {
    Unsigned(u64),
    Float(u32),
    Text(&'static str),
    Why,
    None,
}

/// A code and its arguments, with what makes its sentence where one is shown.
#[derive(Clone, Copy, Debug)]
struct Leaf {
    code: &'static str,
    args: [Arg; ARGS],
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    say: fn(&Refused, &mut std::fmt::Formatter<'_>) -> std::fmt::Result,
}

impl Arg {
    /// The argument the shared type carries; `nested` makes a `Why`'s.
    fn argument(self, nested: impl FnOnce() -> Argument) -> Argument {
        match self {
            Arg::Unsigned(n) => Argument::Unsigned(n),
            Arg::Float(bits) => Argument::Float(bits),
            Arg::Text(text) => Argument::Text(text),
            // `None` follows the last argument held, so is never one.
            Arg::Why | Arg::None => nested(),
        }
    }
}

impl Leaf {
    fn held(&self) -> &[Arg] {
        let n = self.args.iter().position(|a| *a == Arg::None);
        &self.args[..n.unwrap_or(ARGS)]
    }
}

/// What the mixer, a player or the sounds refused, and how to fix it: a code, its
/// arguments, and the refusal it nests, if any.
#[derive(Clone, Copy, Debug)]
pub struct Refused {
    leaf: Leaf,
    why: Option<Leaf>,
}

impl PartialEq for Refused {
    fn eq(&self, other: &Refused) -> bool {
        let same = |a: &Leaf, b: &Leaf| (a.code, a.args) == (b.code, b.args);
        let why = match (&self.why, &other.why) {
            (Some(a), Some(b)) => same(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same(&self.leaf, &other.leaf) && why
    }
}
impl Eq for Refused {}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (self.leaf.say)(self, f)
    }
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
impl std::error::Error for Refused {}

/// A value a refusal's argument holds, and the value its sentence reads back.
trait Held: Sized {
    fn hold(self, why: &mut Option<Leaf>) -> Arg;
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    fn back(r: &Refused, at: usize) -> Self;
}
macro_rules! unsigned {
    ($($t:ty),*) => {$(
        impl Held for $t {
            fn hold(self, _: &mut Option<Leaf>) -> Arg {
                Arg::Unsigned(self as u64)
            }
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            fn back(r: &Refused, at: usize) -> $t {
                match r.leaf.args[at] {
                    Arg::Unsigned(n) => n as $t,
                    _ => unreachable!("an unsigned argument"),
                }
            }
        }
    )*};
}
unsigned!(u64, u32);
impl Held for f32 {
    fn hold(self, _: &mut Option<Leaf>) -> Arg {
        Arg::Float(self.to_bits())
    }
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    fn back(r: &Refused, at: usize) -> f32 {
        match r.leaf.args[at] {
            Arg::Float(bits) => f32::from_bits(bits),
            _ => unreachable!("a float argument"),
        }
    }
}
impl Held for &'static str {
    fn hold(self, _: &mut Option<Leaf>) -> Arg {
        Arg::Text(self)
    }
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    fn back(r: &Refused, at: usize) -> &'static str {
        match r.leaf.args[at] {
            Arg::Text(text) => text,
            _ => unreachable!("a text argument"),
        }
    }
}
impl Held for Refused {
    fn hold(self, why: &mut Option<Leaf>) -> Arg {
        *why = Some(self.leaf);
        Arg::Why
    }
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    fn back(r: &Refused, _: usize) -> Refused {
        let leaf = r.why.expect("a refusal that nests one holds it");
        Refused { leaf, why: None }
    }
}

impl Refused {
    pub fn code(&self) -> &'static str {
        self.leaf.code
    }

    /// The refusal as the shared type carries it: for a panic, or a test.
    pub fn data(&self) -> Refusal {
        let arguments = |leaf: &Leaf, why: Option<&Leaf>| -> Vec<Argument> {
            let args = leaf.held().iter();
            args.map(|a| {
                a.argument(|| {
                    let leaf = *why.expect("a refusal that nests one holds it");
                    Argument::Nested(Box::new(Refused { leaf, why: None }.data()))
                })
            })
            .collect()
        };
        Refusal {
            code: self.leaf.code,
            arguments: arguments(&self.leaf, self.why.as_ref()),
        }
    }
}

/// Storage for one refusal's wire bytes, reserved when it is made: writing a refusal
/// into it allocates nothing, and one that would not fit in [`RECEIPT`] bytes is
/// written as the overflow code `E0002`. It writes through the shared encoder
/// ([`Refusal::write`]), into a refusal and a nested one whose arguments it keeps.
pub struct Receipt {
    pub bytes: Vec<u8>,
    outer: Refusal,
    inner: Option<Box<Refusal>>,
}

impl Default for Receipt {
    fn default() -> Receipt {
        let empty = || Refusal {
            code: "",
            arguments: Vec::with_capacity(ARGS),
        };
        Receipt {
            bytes: Vec::with_capacity(RECEIPT),
            outer: empty(),
            inner: Some(Box::new(empty())),
        }
    }
}

impl Receipt {
    pub fn write(&mut self, r: &Refused) {
        let fill = |to: &mut Refusal, leaf: &Leaf, inner: &mut Option<Box<Refusal>>| {
            to.code = leaf.code;
            for a in leaf.held() {
                let nested = || Argument::Nested(inner.take().expect("one nested refusal"));
                to.arguments.push(a.argument(nested));
            }
        };
        let mut inner = self.inner.take();
        if let (Some(why), Some(nested)) = (&r.why, inner.as_mut()) {
            fill(nested, why, &mut None);
        }
        fill(&mut self.outer, &r.leaf, &mut inner);
        let bytes = &mut self.bytes;
        bytes.clear();
        let written = self.outer.write(|chunk: &[u8]| {
            let fits = bytes.len() + chunk.len() <= RECEIPT;
            fits.then(|| bytes.extend_from_slice(chunk)).ok_or(())
        });
        if written.is_err() {
            bytes.clear();
            bytes.extend_from_slice(b"\0E0002");
        }
        // The nested refusal and both argument lists are kept for the next.
        for a in self.outer.arguments.drain(..) {
            if let Argument::Nested(nested) = a {
                inner = Some(nested);
            }
        }
        if let Some(nested) = inner.as_mut() {
            nested.arguments.clear();
        }
        self.inner = inner;
    }
}

/// Raises a refusal of the game's own making as a panic: its sentence in development,
/// its code and arguments in a delivery build.
#[cfg_attr(debug_assertions, track_caller)]
pub(crate) fn raise(r: Refused) -> ! {
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    panic!("{r}");
    #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
    raise_refusal(r.data())
}

/// What makes a refusal's sentence, where one is shown.
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
type Say = fn(&Refused, &mut std::fmt::Formatter<'_>) -> std::fmt::Result;
#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
type Say = ();

/// A refusal of a code and its arguments, made in one place for every code.
#[inline(never)]
fn made(code: &'static str, held: &[Arg], why: Option<Leaf>, _say: Say) -> Refused {
    let mut args = [Arg::None; ARGS];
    args[..held.len()].copy_from_slice(held);
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    let leaf = Leaf {
        code,
        args,
        say: _say,
    };
    #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
    let leaf = Leaf { code, args };
    Refused { leaf, why }
}

macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[allow(dead_code, unused_mut, unused_assignments)] pub(crate) fn $name($($arg: $ty),*) -> Refused {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            fn say(_r: &Refused, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let mut _at = 0;
                $( let $arg = <$ty as Held>::back(_r, _at); _at += 1; )*
                write!(f, $message)
            }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            let say = ();
            let mut why = None;
            made($code, &[$( $arg.hold(&mut why) ),*], why, say)
        } )*
    };
}

// The web build reads these declarations for the sidecar, so both builds say the same.
// A sound's or a bus's name is its id; the page names it from the sidecar.
refusals! {
    batch_bytes(at: u64) = "E0450": "the bytes are not a batch of audio commands: they end, or hold what no command is, at offset {at}";
    batch_rate(rate: u32, mine: u32) = "E0451": "the batch is at {rate} Hz, the mixer at {mine}: make the stream at its rate";
    batch_tick_rate(hz: u32) = "E0452": "a tick rate is from 1 to the sample rate, not {hz}";
    batch_not_begun(history: u64) = "E0453": "history {history} is not the one that plays: a history's first batch begins `History`";
    batch_older(history: u64, now: u64) = "E0454": "history {history} is older than {now}: a new history's number is greater";
    batch_rate_changed(history: u64, ticks: u32, hz: u32) = "E0455": "history {history} ticks at {ticks}, not {hz}: a new rate is a new history";
    batch_missing(first: u64, taken: u64) = "E0456": "the batch begins at sequence {first}, past {taken}: a batch is missing";
    command(sequence: u64, tick: u64, why: Refused) = "E0457": "the command at sequence {sequence}, for tick {tick}, is refused: {why}";
    offset_past(length: u64, offset: u32) = "E0458": "an offset is under its tick's {length} samples, not {offset}: stamp a later tick";
    history_not_first() = "E0459": "a `History` is the first command of its history's first batch";
    listener_not_finite() = "E0483": "a listener's position and rotation are finite: place it where a pose is";
    shot_stuck(sound: u64, pitch: u32) = "E0484": "the one-shot of sound {sound:#018x} at pitch {pitch}/65536 never moves: raise its pitch";
    voice_unbounded(sound: u64) = "E0462": "a voice's gain and pitch are from 0 up to 256, at both ends of their tracks: the voice of sound {sound:#018x} is not";
    unknown_bus(bus: u64) = "E0463": "the bus {bus:#018x} is not registered: add it with `Audio::bus`";
    unknown_sound(sound: u64) = "E0464": "the sound {sound:#018x} is not registered: add it with `Audio::sound`";
    place_not_finite() = "E0465": "a place is finite: place a sound at a pose";
    no_history() = "E0466": "the mixer plays no history: push a batch that begins with `History`";
    render_rate(now: u32, hz: u32) = "E0467": "the history ticks at {now}, not {hz}: a new tick rate begins a new history";
    render_from(next: u64, from: u64, to: u64) = "E0468": "a render continues from tick {next}, not {from}..{to}";
    render_size(frames: u64, bytes: u64, most: u64) = "E0469": "a render of {frames} frames needs {bytes} bytes in one buffer, past the {most} one holds on every architecture: render fewer ticks at a time";
    render_alloc(frames: u64) = "E0470": "a render of {frames} frames cannot be allocated: render fewer ticks at a time";
    shift_short() = "E0471": "a shift leaves the next tick a frame at least: shift by less";
    sounds_bytes(at: u64) = "E0472": "the sounds' bytes are refused: they end, or hold what no sound is, at offset {at}";
    bus_twice(bus: u64) = "E0473": "the bus {bus:#018x} is registered twice";
    sound_twice(sound: u64) = "E0474": "the sound {sound:#018x} is twice";
    sound_refused(sound: u64, why: &'static str) = "E0475": "the sound {sound:#018x} is refused: {why}";
    bus_same_id(bus: u64) = "E0476": "a bus has the id {bus:#018x} of another bus: give it another name";
    sound_same_id(sound: u64) = "E0477": "a sound has the id {sound:#018x} of another sound: give it another name";
    ratio(what: &'static str, x: f32) = "E0478": "a {what} is a finite ratio from 0 up to 256, not {x}";
    cue_not_play(name: &'static str, at: u64) = "E0479": "a `{name}` cue holds a `Play`: its payload ends, or holds what no `Play` is, at offset {at}";
    listener_on_instance() = "E0480": "a `Listener` is declared on an instance, which has no pose: declare it on the entity that hears";
    two_listeners(a: u32, b: u32, c: u32, d: u32) = "E0481": "two entities declare a `Listener` ({a}v{b} and {c}v{d}): a world has one listener, so declare it on one entity";
    no_rate() = "E0482": "a mixer renders above zero frames a second";
    sound_heard_plain(sound: u64) = "E0486": "the sound {sound:#018x} sets a filter or a distance model, and this mixer plays neither: make it with `Mixer::new`, or build the page again";
}

/// The offset a refused decode names.
pub fn at(e: &exact_game_core::data::DecodeError) -> u64 {
    use exact_game_core::data::DecodeError::*;
    match e {
        End { at } | Invalid { at, .. } => *at as u64,
        _ => u64::MAX,
    }
}
