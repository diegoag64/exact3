//! One session, which the browser's shell and the window's host both hold: what
//! each host returns for the same calls (checks 1, 2, 4 and 5 of its acceptance).
//! Each `seeded_` test is a failure a check refuses.
mod both;

use both::*;
use exact_game_core::data::{self, Data, DecodeError, Reader as DataReader, Shape, Writer};
use exact_game_core::{Game, Input, InputEvent, InputKind, Player, Pointer, PointerPhase};
use exact_game_core::{Present, Read, Registration, Settings, Tick, ViewTick, World as Ticked};
use exact_game_native::{Event, Note, Options, Start, World, VIEW};
use exact_game_session::{Seed as Shared, MOST};
use exact_game_web::Session as Shell;
use exact_game_web::WebGame;
use exact_game_web_sounding::Sounding;
use exact_gpu_device::{Command, Frame};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

#[cfg(debug_assertions)]
fn refused(check: Check, why: &str) {
    let error = check.expect_err("the seeded failure was not refused");
    assert!(error.contains(why), "refused for another reason: {error}");
}

// 1. One implementation, shown by what each host returns.

#[derive(Clone, Debug)]
enum Step {
    Attach([f32; 2], f32),
    /// A size in pixels at a scale, as a window gives it.
    Resize([u32; 2], f64),
    Input(InputKind, bool),
    Advance(u64),
    Frame(f32),
    Report(f32),
    Save,
    Load(u64),
    Rebuild(u32),
    Hold,
    Rewind,
    Confirm,
}

const SCALES: [f64; 5] = [1.0, 1.25, 1.5, 2.0, 3.0];

fn step(rng: &mut Rng, generation: &mut u32) -> Step {
    let phase = |rng: &mut Rng| [0.0, 0.25, 0.5, 1.0, 1.5][rng.below(5) as usize];
    let scale = |rng: &mut Rng| SCALES[rng.below(5) as usize];
    match rng.below(12) {
        0 => Step::Attach([100.0, 80.5 + rng.below(9000) as f32], scale(rng) as f32),
        1 => Step::Resize(
            [1 + rng.below(400) as u32, 1 + rng.below(9000) as u32],
            scale(rng),
        ),
        2 => {
            let action = ["gust", "right", "left"][rng.below(3) as usize].to_string();
            let kind = match rng.below(3) {
                0 => InputKind::Pressed(action),
                1 => InputKind::Released(action),
                _ => InputKind::Pointer(Pointer {
                    position: [rng.below(9000) as i32, 64],
                    view_size: [10240, 7680],
                    view: 0,
                    phase: PointerPhase::Down,
                    ray: None,
                }),
            };
            Step::Input(kind, rng.below(6) == 0)
        }
        3 | 4 => Step::Advance(rng.below(12)),
        5 => Step::Frame(phase(rng)),
        6 => Step::Report(phase(rng)),
        7 => Step::Save,
        8 => Step::Load(rng.below(3)),
        9 => {
            *generation += u32::from(rng.below(4) != 0);
            Step::Rebuild(*generation)
        }
        10 => [Step::Hold, Step::Rewind][rng.below(2) as usize].clone(),
        _ => Step::Confirm,
    }
}

/// What the two hosts hold for a script: the shell, the world and its recorder,
/// a reader of each, and the saves a load reads.
struct Pair {
    shell: Shell,
    world: World,
    shown: Recorder,
    readers: [exact_game_session::Reader; 2],
    saved: Vec<u8>,
    other: Vec<u8>,
}

fn pair(seeds: [Option<Shared>; 2]) -> Result<Pair, String> {
    let view = Some((POINTS, 1.0));
    let mut shell = shell::<Sounding>(args(0), seeds[0], view)?;
    let (mut world, shown) = world::<Sounding>(args(0), seeds[1], (POINTS, 1.0))?;
    let readers = [shell.reader(), world.reader()];
    let mut other = both::shell::<Other>(args(0), None, None)?;
    ensure!(
        other.advance(5) == 0 && other.save() == 0,
        "{}",
        other.message
    );
    // Both start with the frame that makes the view's target.
    let (code, made) = (shell.frame(0, 1.0), world.draw(1.0, false, &mut |_| {}));
    ensure!(
        code == 0 && made.is_ok(),
        "the first frame: {}",
        shell.message
    );
    shown.take();
    let (saved, other) = (vec![], other.output.clone());
    Ok(Pair {
        shell,
        world,
        shown,
        readers,
        saved,
        other,
    })
}

/// Runs one step on both hosts: what each returned.
fn run(p: &mut Pair, step: &Step) -> [Out; 2] {
    let (shell, world) = (&mut p.shell, &mut p.world);
    let none = |_: &()| 0;
    match step.clone() {
        Step::Attach([w, h], scale) => {
            let code = shell.attach(0, w, h, scale);
            let done = world.session.attach(VIEW, [w, h], scale).map(drop);
            [
                of_shell(shell, code, false),
                of_window(done.map_err(String::from), world, none),
            ]
        }
        Step::Resize(pixels, scale) => {
            let [w, h] = pixels.map(|v| (v as f64 / scale) as f32);
            let code = shell.resize(0, w, h, scale as f32);
            let done = world
                .apply(Event::Size(pixels, scale))
                .and_then(|()| world.follow());
            [of_shell(shell, code, false), of_window(done, world, none)]
        }
        Step::Input(kind, stale) => {
            let next = shell.next_tick();
            let at = Tick(next.saturating_sub(u64::from(stale)));
            let event = InputEvent {
                at,
                player: Player(0),
                kind,
            };
            shell.bytes = data::encode(&event);
            let code = shell.input();
            let done = world.session.input(event).map_err(String::from);
            [of_shell(shell, code, false), of_window(done, world, none)]
        }
        Step::Advance(n) => {
            let code = shell.advance(n);
            let done = world.session.advance(n).map_err(String::from);
            [of_shell(shell, code, false), of_window(done, world, none)]
        }
        Step::Frame(phase) => {
            let code = shell.frame(0, phase);
            let done = world.draw(phase, false, &mut |_| {});
            let shown = p.shown.take();
            let frame = |_: &_| {
                shown
                    .as_ref()
                    .map_or(0, |f| digest(&exact_gpu_device::encode(f)))
            };
            [of_shell(shell, code, true), of_window(done, world, frame)]
        }
        Step::Report(phase) => {
            let code = shell.report(0, phase);
            let done = world
                .session
                .report_bytes(VIEW, phase)
                .map_err(String::from);
            [
                of_shell(shell, code, true),
                of_window(done, world, |b| digest(b)),
            ]
        }
        Step::Save => {
            let code = shell.save();
            if code == 0 {
                p.saved.clone_from(&shell.output);
            }
            let done = world.session.save().map_err(String::from);
            [
                of_shell(shell, code, true),
                of_window(done, world, |b| digest(b)),
            ]
        }
        Step::Load(which) => {
            let bytes = [p.saved.clone(), p.other.clone(), b"no save".to_vec()];
            let bytes = &bytes[which as usize];
            shell.bytes.clone_from(bytes);
            let code = shell.load();
            let done = world.session.load(bytes).map_err(String::from);
            [of_shell(shell, code, false), of_window(done, world, none)]
        }
        Step::Rebuild(generation) => {
            let code = shell.rebuild(generation);
            let done = world.session.rebuild(generation).map_err(String::from);
            [of_shell(shell, code, false), of_window(done, world, none)]
        }
        Step::Hold => {
            let code = shell.hold();
            let done = world.session.hold().map_err(String::from);
            [of_shell(shell, code, false), of_window(done, world, none)]
        }
        Step::Rewind => {
            let code = shell.rewind();
            let done = world.session.rewind().map_err(String::from);
            [of_shell(shell, code, false), of_window(done, world, none)]
        }
        Step::Confirm => {
            let code = shell.confirm();
            let done = world.session.confirm().map_err(String::from);
            [of_shell(shell, code, false), of_window(done, world, none)]
        }
    }
}

/// After a step: the world's hash, and what each host's reader reads.
/// A host's hash and what its reader read: how many it lost, and the entries.
type Held = (String, (u64, Vec<exact_game_session::Entry>));

fn after(p: &mut Pair) -> Result<[Held; 2], String> {
    ensure!(p.shell.hash() == 0, "{}", p.shell.message);
    let shell = String::from_utf8_lossy(&p.shell.output).into_owned();
    let window = format!("{:016x}", p.world.session.hash()?);
    let reader = p.readers[0].clone();
    let read = read_shell(&mut p.shell, &reader)?;
    let reader = p.readers[1].clone();
    Ok([(shell, read), (window, read_window(&mut p.world, &reader)?)])
}

fn scripts(count: u64, seeds: [Option<Shared>; 2]) -> Check {
    let mut refusals = 0;
    for script in 0..count {
        let mut p = pair(seeds)?;
        let (mut rng, mut generation) = (Rng(0x9e37_79b9_7f4a_7c15 ^ (script + 1)), 1);
        for at in 0..40 {
            let step = step(&mut rng, &mut generation);
            let [shell, window] = run(&mut p, &step);
            let where_ = format!("script {script}, step {at} ({step:?})");
            ensure!(
                shell == window,
                "{where_}: the browser's shell returned {shell:?}, the window's {window:?}"
            );
            refusals += u64::from(!matches!(shell, Out::Done(_)));
            let [shell, window] = after(&mut p)?;
            ensure!(
                shell == window,
                "{where_}: after it the browser's shell holds {shell:?}, the window's {window:?}"
            );
        }
    }
    // A script whose steps were all accepted would not compare refusals.
    ensure!(refusals > count, "only {refusals} steps were refused");
    Ok(())
}

#[test]
fn one_both_hosts_return_the_same_for_two_hundred_scripts() {
    scripts(200, [None, None]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_one_the_browsers_old_size_rule_in_one_host_is_refused() {
    refused(
        scripts(200, [Some(Shared::OldSizeRule), None]),
        "the browser's shell returned",
    );
}

// 2. Sizes.

/// Points, a scale and the target in pixels, or none where both refuse.
type Row = ([f32; 2], f32, Option<[u32; 2]>);
const SIZES: &[Row] = &[
    ([800.0, 600.0], 1.0, Some([800, 600])),
    ([800.0, 600.0], 1.25, Some([1000, 750])),
    ([333.0, 201.0], 1.5, Some([500, 302])),
    ([100.4, 100.6], 1.0, Some([100, 101])),
    ([640.3, 480.2], 2.0, Some([1281, 960])),
    ([341.5, 255.25], 3.0, Some([1025, 766])),
    ([0.5, 10.0], 1.0, Some([1, 10])),
    ([0.3, 10.0], 3.0, Some([1, 30])),
    ([0.3, 10.0], 1.0, None),
    ([0.0, 10.0], 2.0, None),
    ([10.0, -4.0], 1.0, None),
    ([8192.0, 100.0], 1.0, Some([8192, 100])),
    ([8192.4, 1.0], 1.0, Some([8192, 1])),
    ([8192.5, 1.0], 1.0, None),
    ([4096.5, 10.0], 2.0, None),
    ([2730.9, 10.0], 3.0, None),
    ([6553.6, 10.0], 1.25, Some([8192, 13])),
    ([f32::NAN, 10.0], 1.0, None),
    ([f32::INFINITY, 10.0], 1.0, None),
    ([10.0, 10.0], 0.0, None),
    ([10.0, 10.0], f32::NAN, None),
];

/// The size of the first target a frame makes.
fn target(frame: &Frame) -> Option<[u32; 2]> {
    frame.commands.iter().find_map(|c| match c {
        Command::CreateTexture(_, desc) => Some([desc.size.width, desc.size.height]),
        _ => None,
    })
}

fn sizes(seeds: [Option<Shared>; 2]) -> Check {
    for &(points, scale, want) in SIZES {
        let mut shell = shell::<Sounding>(args(0), seeds[0], None)?;
        let code = shell.attach(0, points[0], points[1], scale);
        let browser = match code {
            0 => Ok(target(&shell.shared().made())),
            _ => Err(format!("{}: {}", shell.code, shell.message)),
        };
        let mut session = session::<Sounding>(args(0), seeds[1])?;
        let pixels = session.pixels(points, scale).map_err(String::from);
        let window = session.attach(VIEW, points, scale).map_err(String::from);
        let window = window.map(|_| target(&session.made()));
        let row = format!("{points:?} at {scale}");
        ensure!(
            browser == window,
            "{row}: the browser's shell made {browser:?}, the window's {window:?}"
        );
        let want_text = want.map(Some);
        ensure!(
            window.as_ref().ok() == want_text.as_ref(),
            "{row}: the target is {window:?}, not {want:?}"
        );
        ensure!(
            pixels.as_ref().ok() == want.as_ref(),
            "{row}: the window's display is {pixels:?} pixels, not {want:?}"
        );
        if want.is_none() {
            ensure!(
                browser.as_ref().is_err_and(|e| e.starts_with("E0106")),
                "{row}: refused as {browser:?}, not E0106"
            );
        }
    }
    ensure!(MOST == 8192, "the most pixels a side is {MOST}");
    Ok(())
}

#[test]
fn two_both_hosts_make_the_same_target_or_refuse_alike() {
    sizes([None, None]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_two_a_target_truncated_is_refused() {
    refused(
        sizes([None, Some(Shared::Truncates)]),
        "the browser's shell made",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_two_the_old_rule_that_refuses_a_fractional_pixel_is_refused() {
    refused(
        sizes([Some(Shared::OldSizeRule), None]),
        "the browser's shell made",
    );
}

// 4. Identity on load.

fn identity(seed: Option<Shared>) -> Check {
    let view = Some((POINTS, 1.0));
    let mut ours = shell::<Sounding>(args(0), seed, view)?;
    let mut theirs = shell::<Other>(args(0), seed, view)?;
    ensure!(ours.advance(3) == 0 && ours.save() == 0, "{}", ours.message);
    let save = ours.output.clone();
    ensure!(
        theirs.advance(3) == 0 && theirs.save() == 0,
        "{}",
        theirs.message
    );
    let other = theirs.output.clone();
    // The browser's shell.
    for (shell, bytes, name) in [
        (&mut ours, &other, "Sounding"),
        (&mut theirs, &save, "Other"),
    ] {
        shell.bytes.clone_from(bytes);
        let code = shell.load();
        ensure!(
            code == 1 && shell.code == "E0116",
            "the browser's {name} loaded another game's save: {code}, {}",
            shell.message
        );
    }
    ours.bytes.clone_from(&save);
    ensure!(ours.load() == 0, "{}", ours.message);
    // The window's host, each game with the identity its crate states.
    let mut window = session::<Sounding>(args(0), seed)?;
    let mut theirs = session::<Other>(args(0), seed)?;
    for (window, bytes, name) in [
        (&mut window, &other, "Sounding"),
        (&mut theirs, &save, "Other"),
    ] {
        let refusal = window.load(bytes).err().map(String::from);
        ensure!(
            refusal.as_deref().is_some_and(
                |r| r.starts_with("E0116: ") && r.ends_with("fix: load a save this game wrote")
            ),
            "the window's {name} loaded another game's save: {refusal:?}"
        );
    }
    window.load(&save)?;
    theirs.load(&other)?;
    Ok(())
}

#[test]
fn four_a_save_of_another_game_is_refused_by_name_on_both_hosts() {
    identity(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_four_the_identity_check_removed_in_the_session_is_refused() {
    refused(
        identity(Some(Shared::LoadAnyIdentity)),
        "loaded another game's save",
    );
}

// 5. Poison.

const PANIC_AT: u64 = 7;
const POISONED: &str = "E0001: game panicked; fix: open a new session from a save";

fn poison(seed: Option<Shared>) -> Check {
    let panicked = format!("fixture panic at tick {PANIC_AT}");
    // The browser's shell: the message once, then the poisoned refusal.
    let mut shell = shell::<Sounding>(args(PANIC_AT), seed, Some((POINTS, 1.0)))?;
    let save = {
        ensure!(shell.save() == 0, "{}", shell.message);
        shell.output.clone()
    };
    let code = shell.advance(PANIC_AT + 2);
    let first = of_shell(&shell, code, false);
    ensure!(
        matches!(&first, Out::Poisoned(m) if m.starts_with("E0004: ") && m.contains(&panicked)),
        "the panicking call returned {first:?}"
    );
    shell.output = b"before".to_vec();
    shell.bytes = save;
    type Call<'a> = (&'a str, &'a dyn Fn(&mut Shell) -> u32);
    let calls: [Call; 12] = [
        ("advance", &|s| s.advance(1)),
        ("frame", &|s| s.frame(0, 1.0)),
        ("report", &|s| s.report(0, 1.0)),
        ("hash", &|s| s.hash()),
        ("save", &|s| s.save()),
        ("load", &|s| s.load()),
        ("resize", &|s| s.resize(0, 100.0, 100.0, 1.0)),
        ("rebuild", &|s| s.rebuild(9)),
        ("hold", &|s| s.hold()),
        ("confirm", &|s| s.confirm()),
        ("live", &|s| s.live(1000.0)),
        ("clock", &|s| s.clock(1)),
    ];
    for (name, call) in calls {
        let code = call(&mut shell);
        let out = of_shell(&shell, code, false);
        ensure!(
            out == Out::Poisoned(POISONED.into()),
            "the browser's {name} after the panic returned {out:?}"
        );
    }
    ensure!(
        shell.output == b"before",
        "a frame was drawn after the panic"
    );
    ensure!(
        shell.panicked() && shell.wants_frame(0) == 2,
        "the shell is not poisoned"
    );

    // The window's loop: the message once, then the poisoned refusal, no frame.
    let (mut world, shown) = world::<Sounding>(args(PANIC_AT), seed, (POINTS, 1.0))?;
    let (mut now, mut ended) = (Duration::ZERO, None);
    for _ in 0..30 {
        now += Duration::from_millis(17);
        if let Err(message) = world.turn(now) {
            ended = Some(message);
            break;
        }
    }
    ensure!(
        ended
            .as_ref()
            .is_some_and(|m| m.starts_with("E0004: ") && m.contains(&panicked)),
        "the window's turn ended with {ended:?}"
    );
    shown.take();
    for turn in 0..3 {
        now += Duration::from_millis(17);
        let out = of_window(world.turn(now), &world, |_| 0);
        ensure!(
            out == Out::Poisoned(POISONED.into()),
            "the window's turn {turn} after the panic returned {out:?}"
        );
    }
    let out = of_window(world.session.save().map_err(String::from), &world, |_| 0);
    ensure!(
        out == Out::Poisoned(POISONED.into()),
        "the window's save returned {out:?}"
    );
    let out = of_window(world.draw(1.0, false, &mut |_| {}), &world, |_| 0);
    ensure!(
        out == Out::Poisoned(POISONED.into()),
        "the window's draw returned {out:?}"
    );
    ensure!(shown.take().is_none(), "the window drew after the panic");

    // The loop on the world's thread ends with the note, which carries the message.
    let (mut world, _) = both::world::<Sounding>(args(PANIC_AT), seed, (POINTS, 1.0))?;
    let (_events, rx) = mpsc::channel();
    let note = world.run_by(rx, Simulated::new(Duration::from_secs(2), vec![]));
    ensure!(
        matches!(&note, Note::Stopped(m) if m.contains(&panicked)),
        "the window's loop ended with {note:?}"
    );
    Ok(())
}

#[test]
fn five_a_panic_poisons_both_hosts_once_and_every_later_call_is_refused() {
    poison(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_five_a_call_that_clears_the_poison_is_refused() {
    refused(
        poison(Some(Shared::ClearsPoison)),
        "after the panic returned",
    );
}

#[derive(Clone, Default)]
struct PanickingArgs;

impl Data for PanickingArgs {
    fn encode(&self, _: &mut Writer) {
        panic!("argument encode panic");
    }

    fn decode(reader: &mut DataReader) -> Result<Self, DecodeError> {
        reader.u8().map(|_| PanickingArgs)
    }

    fn shape() -> Shape {
        Shape::U8
    }
}

struct PanickingArgsGame;

impl Game for PanickingArgsGame {
    type Args = PanickingArgs;

    fn registration() -> Registration {
        Registration::new()
    }

    fn setup(_: &mut Ticked, _: &Self::Args) {}

    fn tick(_: &mut Ticked, _: &Input, _: &Self::Args) {}
}

fn factory_panics(
    _: exact_game_native::Run,
    _: exact_game_session::Reader,
) -> exact_game_native::Consumer {
    panic!("consumer factory panic")
}

fn stopped<G: Game<Args: Send>>(start: Start<G>) -> Note {
    let options = Options {
        title: "guarded construction",
        start,
        bindings: exact_game_native::Bindings::new(),
        size: POINTS,
    };
    let (events, rx) = mpsc::channel();
    let (notes, note) = mpsc::channel();
    let display = |_| Ok(Box::new(Recorder::default()) as Box<dyn exact_game_native::Display>);
    let thread = exact_game_native::spawn(
        options,
        &exact_game_native::Command::default(),
        display,
        rx,
        None,
        move |n| drop(notes.send(n)),
    )
    .unwrap();
    let stopped = note.recv().unwrap();
    assert!(
        note.try_recv().is_err(),
        "construction sent more than one note"
    );
    drop(events);
    thread.join().expect("the world thread catches the panic");
    stopped
}

#[test]
fn argument_encoding_runs_inside_the_session_guard() {
    let note = stopped(Start::<PanickingArgsGame>::new(
        exact_game_core::Identity::default(),
        PanickingArgs,
    ));
    assert!(
        matches!(&note, Note::Stopped(message) if message.starts_with("E0004: ") && message.contains("argument encode panic")),
        "encoding ended with {note:?}"
    );
}

#[test]
fn a_consumer_factory_runs_inside_the_session_guard() {
    let start = Start::<Sounding>::new(Sounding::identity(), args(0)).consumer(factory_panics);
    let note = stopped(start);
    assert!(
        matches!(&note, Note::Stopped(message) if message.starts_with("E0004: ") && message.contains("consumer factory panic")),
        "the factory ended with {note:?}"
    );
}

/// A simulated time with no events: each wait advances it, and it closes at `end`.
struct Simulated {
    now: Duration,
    end: Duration,
}

impl Simulated {
    fn new(end: Duration, _: Vec<()>) -> Simulated {
        Simulated {
            now: Duration::ZERO,
            end,
        }
    }
}

impl exact_game_native::Time for Simulated {
    fn now(&mut self) -> Duration {
        self.now
    }
    fn wait(&mut self, _: &mpsc::Receiver<Event>, wait: Duration) -> exact_game_native::Got {
        self.now = self.now.saturating_add(wait.min(Duration::from_millis(5)));
        match self.now >= self.end {
            true => Err(mpsc::RecvTimeoutError::Disconnected),
            false => Err(mpsc::RecvTimeoutError::Timeout),
        }
    }
}

// An unchanged size is no work.

/// Resizes view zero `n` times to the size and scale it has, on both hosts: the
/// commands each then issues, and the target indices it used.
fn unchanged(n: u32, seed: Option<Shared>) -> Result<[usize; 2], String> {
    let mut shell = shell::<Sounding>(args(0), seed, Some((POINTS, 1.25)))?;
    let mut session = session::<Sounding>(args(0), seed)?;
    session.attach(VIEW, POINTS, 1.25)?;
    shell.shared().made();
    session.made();
    for _ in 0..n {
        ensure!(
            shell.resize(0, POINTS[0], POINTS[1], 1.25) == 0,
            "{}",
            shell.message
        );
        session.resize(VIEW, POINTS, 1.25)?;
    }
    let issued = [shell.shared().made(), session.made()].map(|f| f.commands.len());
    // A size that did change still makes one target.
    ensure!(
        shell.resize(0, POINTS[0] + 1.0, POINTS[1], 1.25) == 0,
        "{}",
        shell.message
    );
    let made = shell.shared().made().commands;
    ensure!(
        made.iter()
            .filter(|c| matches!(c, Command::CreateTexture(..)))
            .count()
            == 1,
        "a changed size made {made:?}"
    );
    Ok(issued)
}

fn no_work(seed: Option<Shared>) -> Check {
    for n in [64, 512] {
        let issued = unchanged(n, seed)?;
        ensure!(
            issued == [0, 0],
            "{n} resizes to the size a view has issued {issued:?} commands (browser, window)"
        );
    }
    Ok(())
}

#[test]
fn a_resize_to_the_size_and_scale_a_view_has_issues_nothing() {
    no_work(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_resize_that_remakes_an_unchanged_target_is_refused() {
    refused(no_work(Some(Shared::ResizeRemakes)), "issued [");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_four_a_default_identity_is_refused() {
    refused(
        identity(Some(Shared::DefaultIdentity)),
        "loaded another game's save",
    );
}

// A held window run makes one world.

/// How many times each counted game's setup and producers ran: one row a test.
#[derive(Clone)]
struct CountedArgs {
    game: exact_game_web_sounding::Args,
    witness: Arc<[AtomicU64; 2]>,
}

impl Default for CountedArgs {
    fn default() -> Self {
        CountedArgs {
            game: Default::default(),
            witness: Arc::new([AtomicU64::new(0), AtomicU64::new(0)]),
        }
    }
}

impl Data for CountedArgs {
    fn encode(&self, writer: &mut Writer) {
        self.game.encode(writer);
    }

    fn decode(reader: &mut DataReader) -> Result<Self, DecodeError> {
        Ok(CountedArgs {
            game: exact_game_web_sounding::Args::decode(reader)?,
            ..Default::default()
        })
    }

    fn shape() -> Shape {
        exact_game_web_sounding::Args::shape()
    }

    fn skip(reader: &mut DataReader) -> Result<(), DecodeError> {
        exact_game_web_sounding::Args::skip(reader)
    }
}

/// Sounding, counting its setup in the witness its arguments own.
struct Counted;
impl Game for Counted {
    type Args = CountedArgs;
    fn registration() -> Registration {
        Sounding::registration()
    }
    fn setup(w: &mut Ticked, args: &Self::Args) {
        args.witness[0].fetch_add(1, Ordering::Relaxed);
        Sounding::setup(w, &args.game)
    }
    fn tick(w: &mut Ticked, input: &Input, args: &Self::Args) {
        Sounding::tick(w, input, &args.game)
    }
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        Sounding::present(w, p, settings)
    }
    fn view(w: &Read, v: &mut ViewTick) {
        Sounding::view(w, v)
    }
}

/// `--window --held --ticks 3` through the window's world thread, on a display
/// that records: the game's setup and its producers each run once.
fn held_once(seed: Option<exact_game_native::Seed>) -> Check {
    let witness = Arc::new([AtomicU64::new(0), AtomicU64::new(0)]);
    let counted = CountedArgs {
        game: args(0),
        witness: witness.clone(),
    };
    let start = Start::<Counted>::new(Sounding::identity(), counted);
    let producer_witness = witness.clone();
    let start = start.seed(SEED).producers(move |renderer| {
        producer_witness[1].fetch_add(1, Ordering::Relaxed);
        Sounding::producers(renderer);
    });
    let options = Options {
        title: "counted",
        start,
        bindings: exact_game_native::Bindings::new(),
        size: POINTS,
    };
    let command = exact_game_native::Command {
        held: true,
        window: true,
        ticks: 3,
        seed,
        ..Default::default()
    };
    let (events, rx) = mpsc::channel();
    let (notes, note) = mpsc::channel();
    let display = |_| Ok(Box::new(Recorder::default()) as Box<dyn exact_game_native::Display>);
    let thread = exact_game_native::spawn(options, &command, display, rx, None, move |n| {
        drop(notes.send(n))
    })?;
    let note = note.recv().map_err(|e| e.to_string())?;
    drop(events);
    thread.join().map_err(|_| "the world's thread panicked")?;
    ensure!(
        matches!(note, Note::Closed(_)),
        "the held run ended with {note:?}"
    );
    let [setups, producers] = [0, 1].map(|at| witness[at].load(Ordering::Relaxed));
    ensure!(
        setups == 1 && producers == 1,
        "a held window run ran the game's setup {setups} times and its producers {producers}"
    );
    Ok(())
}

#[test]
fn a_held_window_run_makes_one_world() {
    held_once(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_held_window_run_that_makes_a_world_first_is_refused() {
    refused(
        held_once(Some(exact_game_native::Seed::HeldMakesTwice)),
        "setup 2 times",
    );
}

// The device-pixel round trip.

/// What a browser reports for a box of `device` pixels at `ratio` device pixels
/// a CSS pixel, as the page forwards it and the worker passes it: CSS pixels as
/// the browser divides them, then the `f32` of the export's arguments.
fn forwarded(device: u32, ratio: f64) -> (f32, f32) {
    ((f64::from(device) / ratio) as f32, ratio as f32)
}

/// Every device pixel count from 1 to 8,192 at each ratio a display has: the
/// session makes a target of exactly that count. `forwarded` is the page's and
/// the worker's arithmetic, stated once.
fn round_trip(seed: Option<Shared>) -> Check {
    let ratios = [
        1.0,
        1.25,
        1.5,
        1.75,
        2.0,
        2.25,
        2.5,
        2.625,
        3.0,
        3.5,
        4.0,
        f64::from(1.1f32),
    ];
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut session = exact_game_session::Session::new(1, 0);
    #[cfg(debug_assertions)]
    {
        session.seed = seed;
    }
    let _ = seed;
    let mut tried = 0;
    for ratio in ratios {
        for device in 1..=MOST {
            let (css, scale) = forwarded(device, ratio);
            let made = session.pixels([css, css], scale).map_err(String::from);
            ensure!(
                made == Ok([device, device]),
                "a box of {device} device pixels at ratio {ratio} made a target of {made:?}"
            );
            tried += 1;
        }
    }
    ensure!(tried == 12 * 8192, "{tried} sizes were tried");
    Ok(())
}

#[test]
fn every_device_pixel_count_at_every_ratio_makes_a_target_of_that_count() {
    round_trip(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_product_left_unrounded_is_refused() {
    refused(round_trip(Some(Shared::Truncates)), "made a target of");
}
