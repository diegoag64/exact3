//! One game on both hosts: the browser's shell, driven natively as the first
//! game's tests drive it, and the window's `World` under a display that records
//! what it is shown. Each call's outcome is read the way its host returns it.
#![allow(dead_code)]

use exact_game_core::data::{self, Hasher};
use exact_game_core::{Game, Identity, Input, Present, Read, Registration, Settings};
use exact_game_core::{ViewTick, World as Ticked};
use exact_game_native::{Display, Shown, Start, World, VIEW};
use exact_game_session::{Entry, Reader, Renderer, Seed as Shared};
use exact_game_web::{Session as Shell, WebGame};
use exact_game_web_sounding::{Args, Sounding};
use exact_gpu_device::Frame;
use std::cell::RefCell;
use std::rc::Rc;

pub type Check = Result<(), String>;

#[macro_export]
macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

/// The view both hosts attach at the start, in points, and its scale.
pub const POINTS: [f32; 2] = [160.0, 120.0];
pub const SEED: u64 = 0x5e55_1011;

/// Sounding's schema with other logic: it ticks the world every other tick. A
/// save of one is not a save of the other, though the core would load it.
pub struct Other;
impl Game for Other {
    type Args = Args;
    fn registration() -> Registration {
        Sounding::registration()
    }
    fn setup(w: &mut Ticked, args: &Args) {
        Sounding::setup(w, args)
    }
    fn tick(w: &mut Ticked, input: &Input, args: &Args) {
        if w.tick().0.is_multiple_of(2) {
            Sounding::tick(w, input, args)
        }
    }
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        Sounding::present(w, p, settings)
    }
    fn view(w: &Read, v: &mut ViewTick) {
        Sounding::view(w, v)
    }
}
/// The identity `Other` states, as a game crate states its own.
pub const OTHER: Identity = Identity {
    logic: 0x6f74_6865_7201,
    content: 0,
};
impl WebGame for Other {
    fn producers(renderer: &mut Renderer) {
        Sounding::producers(renderer)
    }
    fn identity() -> Identity {
        OTHER
    }
}

pub fn args(panic_at: u64) -> Args {
    Args {
        bodies: 16,
        panic_at,
        ..Args::default()
    }
}

/// The browser's shell with a world of `G` made and, unless `points` is `None`,
/// view zero attached.
pub fn shell<G: WebGame>(
    args: G::Args,
    seed: Option<Shared>,
    view: Option<([f32; 2], f32)>,
) -> Result<Shell, String> {
    let mut shell = Shell::new(1, 0);
    #[cfg(debug_assertions)]
    {
        shell.shared().seed = seed;
    }
    let _ = seed;
    shell.bytes = data::encode(&args);
    shell.bytes.extend(SEED.to_le_bytes());
    ensure!(shell.make::<G>() == 0, "{}", shell.message);
    if let Some(([w, h], scale)) = view {
        ensure!(shell.attach(0, w, h, scale) == 0, "{}", shell.message);
    }
    Ok(shell)
}

/// The window's session of `G`, made as its examples start a game.
pub fn session<G: WebGame>(
    args: G::Args,
    seed: Option<Shared>,
) -> Result<exact_game_session::Session, String> {
    let start = Start::<G>::new(G::identity(), args).seed(SEED);
    let session = start.producers(G::producers).session(None)?;
    #[cfg(debug_assertions)]
    let session = {
        let mut session = session;
        session.seed = seed;
        session
    };
    let _ = seed;
    Ok(session)
}

/// What a display was shown, in order; it presents everything at once.
#[derive(Clone, Default)]
pub struct Recorder(pub Rc<RefCell<Vec<Frame>>>);

impl Display for Recorder {
    fn compiles_source(&self) -> bool {
        true
    }
    fn show(&mut self, frame: Frame, _: bool) -> Result<Shown, String> {
        self.0.borrow_mut().push(frame);
        Ok(Shown::Done(None))
    }
    fn resize(&mut self, _: [u32; 2]) -> Result<(), String> {
        Ok(())
    }
    fn paced(&self) -> bool {
        false
    }
    fn describe(&self) -> String {
        "a recorder".into()
    }
}

impl Recorder {
    /// What was shown since the last call, as one frame: the commands in order and
    /// the last frame's bytes, as the browser's shell encodes made and frame.
    pub fn take(&self) -> Option<Frame> {
        let shown = std::mem::take(&mut *self.0.borrow_mut());
        let bytes = shown.last()?.bytes.clone();
        let commands = shown.into_iter().flat_map(|f| f.commands).collect();
        Some(Frame { commands, bytes })
    }
}

/// The window's world of `G` on a recorder, its view attached as the shell's.
pub fn world<G: WebGame>(
    args: G::Args,
    seed: Option<Shared>,
    view: ([f32; 2], f32),
) -> Result<(World, Recorder), String> {
    let mut session = session::<G>(args, seed)?;
    session.attach(VIEW, view.0, view.1)?;
    let recorder = Recorder::default();
    let world = World::new(session, None, Box::new(recorder.clone()))?;
    Ok((world, recorder))
}

pub fn digest(bytes: &[u8]) -> u64 {
    let mut hasher = Hasher::new();
    hasher.bytes(bytes);
    hasher.finish()
}

/// A call's outcome as its host returns it: done, with a digest of what it
/// returned, or refused, by code and sentence.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Done(u64),
    Refused(String),
    Poisoned(String),
}

/// The shell's outcome for `code`, with `payload` read from its output when done.
pub fn of_shell(shell: &Shell, code: u32, payload: bool) -> Out {
    let refused = format!("{}: {}", shell.code, shell.message);
    match code {
        0 => Out::Done(if payload { digest(&shell.output) } else { 0 }),
        1 => Out::Refused(refused),
        _ => Out::Poisoned(refused),
    }
}

/// The window's outcome: refusals reach its loop as strings, code first.
pub fn of_window<T>(done: Result<T, String>, world: &World, payload: impl Fn(&T) -> u64) -> Out {
    match done {
        Ok(value) => Out::Done(payload(&value)),
        Err(refused) if world.session.poisoned() => Out::Poisoned(refused),
        Err(refused) => Out::Refused(refused),
    }
}

/// What a reader reads in one take: what it lost and the entries.
pub fn read_shell(shell: &mut Shell, reader: &Reader) -> Result<(u64, Vec<Entry>), String> {
    let mut read = (0, vec![]);
    let code = shell.take(reader, &mut |_, u| {
        read.0 += u.lost;
        read.1.extend(u.entries.iter().cloned());
    });
    ensure!(
        code == 0,
        "the shell's reader was refused: {}",
        shell.message
    );
    Ok(read)
}

pub fn read_window(world: &mut World, reader: &Reader) -> Result<(u64, Vec<Entry>), String> {
    let mut read = (0, vec![]);
    world.read(reader, &mut |_, u| {
        read.0 += u.lost;
        read.1.extend(u.entries.iter().cloned());
    })?;
    Ok(read)
}

/// A small deterministic generator for scripts.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}
