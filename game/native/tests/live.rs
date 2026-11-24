//! The session's clock and its deliveries, on both hosts (checks 3 and 6 of its
//! acceptance). Each `seeded_` test is a failure a check refuses.
mod both;

use both::*;
use exact_game_audio::{decode as decode_audio, AudioKind, Batch};
use exact_game_core::{data, InputEvent, InputKind, Player, Sim, Tick};
use exact_game_native::{Event, Note};
use exact_game_session::DeliverySeed;
use exact_game_session::Origin;
use exact_game_session::Seed as Shared;
use exact_game_session::{Reader, Unread};
use exact_game_web::{Session as Shell, WebGame};
use exact_game_web_fixture::Drift;
use exact_game_web_sound::Sound;
use exact_game_web_sounding::{sounds, Sounding};
use std::sync::mpsc;
use std::time::Duration;

fn refused(check: Check, why: &str) {
    let error = check.expect_err("the seeded failure was not refused");
    assert!(error.contains(why), "refused for another reason: {error}");
}

// 3. The clock, once.

/// The browser's worker as `worker.mjs` is: it gives the session the time at each
/// callback, draws when told, and asks for the next callback unless the clock
/// rests. A seeded worker adds a tick of its own when the clock ran none.
struct Worker {
    shell: Shell,
    scheduled: bool,
    suspended: bool,
    ticks_of_its_own: bool,
}

/// What a callback did: the phase the clock read, and the frame drawn, if any.
type Called = Option<(f32, Option<u64>)>;

impl Worker {
    fn start<G: WebGame>(
        args: G::Args,
        seed: Option<Shared>,
        ticks_of_its_own: bool,
    ) -> Result<Worker, String> {
        let mut shell = shell::<G>(args, seed, Some((POINTS, 1.0)))?;
        // The start draws at phase one, then wakes the clock.
        ensure!(shell.frame(0, 1.0) == 0, "{}", shell.message);
        ensure!(shell.clock(2) == 0, "{}", shell.message);
        Ok(Worker {
            shell,
            scheduled: true,
            suspended: false,
            ticks_of_its_own,
        })
    }

    /// A callback at `now` milliseconds, if one was asked for.
    fn callback(&mut self, now: f64) -> Result<Called, String> {
        if !self.scheduled || self.suspended {
            return Ok(None);
        }
        let shell = &mut self.shell;
        ensure!(shell.live(now) == 0, "{}", shell.message);
        let o = shell.output.clone();
        let (draw, rest) = (o[0] & 1 != 0, o[0] & 2 != 0);
        let phase = f32::from_le_bytes(o[1..5].try_into().unwrap());
        let ticks = u32::from_le_bytes(o[5..9].try_into().unwrap());
        if self.ticks_of_its_own && ticks == 0 {
            ensure!(shell.advance(1) == 0, "{}", shell.message);
        }
        let mut drawn = None;
        if draw {
            ensure!(shell.frame(0, phase) == 0, "{}", shell.message);
            drawn = Some(digest(&shell.output));
        }
        self.scheduled = !rest;
        Ok(Some((phase, drawn)))
    }

    /// The page hidden or shown: the clock stops either way and wakes.
    fn suspend(&mut self, hidden: bool) -> Check {
        ensure!(self.shell.clock(3) == 0, "{}", self.shell.message);
        self.suspended = hidden;
        self.scheduled |= !hidden;
        Ok(())
    }

    fn input(&mut self, kind: InputKind) -> Check {
        let at = Tick(self.shell.next_tick());
        let event = InputEvent {
            at,
            player: Player(0),
            kind,
        };
        self.shell.bytes = data::encode(&event);
        ensure!(self.shell.input() == 0, "{}", self.shell.message);
        self.scheduled = true;
        Ok(())
    }
}

/// What happens at a recorded instant of the browser's frames: a frame at a time
/// in milliseconds, the page hidden or shown, or a key down or up.
#[derive(Clone, Debug)]
enum At {
    Frame(f64),
    Hide,
    Show,
    Key(bool),
}

/// Frame times as a browser gives them: steady 60 and 120 Hz, a 3 s stall, a
/// hidden page, a change of rate, a display at 59.94 Hz long enough that a frame
/// comes with no tick due, keys that wake a world at rest, and frames that come
/// unevenly.
fn recorded() -> Vec<At> {
    let mut at = vec![];
    let mut now = 1000.0;
    let steady = |at: &mut Vec<At>, now: &mut f64, hz: f64, n: usize| {
        for _ in 0..n {
            *now += 1000.0 / hz;
            at.push(At::Frame(*now));
        }
    };
    steady(&mut at, &mut now, 60.0, 120);
    at.push(At::Key(true));
    steady(&mut at, &mut now, 120.0, 240);
    at.push(At::Key(false));
    now += 3000.0;
    steady(&mut at, &mut now, 60.0, 30);
    at.push(At::Hide);
    now += 2000.0;
    at.push(At::Show);
    steady(&mut at, &mut now, 60.0, 30);
    steady(&mut at, &mut now, 144.0, 100);
    steady(&mut at, &mut now, 30.0, 20);
    steady(&mut at, &mut now, 60_000.0 / 1001.0, 600);
    at.push(At::Key(true));
    steady(&mut at, &mut now, 60_000.0 / 1001.0, 500);
    at.push(At::Key(false));
    steady(&mut at, &mut now, 60_000.0 / 1001.0, 30);
    for gap in [3.0, 25.0, 16.7, 9.0, 40.0, 1.0].repeat(10) {
        now += gap;
        at.push(At::Frame(now));
    }
    at
}

/// The time a millisecond reading is, as the browser's shell reads it.
fn ms(now: f64) -> Duration {
    Duration::from_nanos((now * 1e6 + 0.5) as u64)
}

/// What a run compared: frames drawn, readings where neither drew, instants where
/// neither read the clock (at rest or hidden), and whether a stall hit the cap.
#[derive(Debug, Default)]
struct Compared {
    frames: u64,
    undrawn: u64,
    unread: u64,
    stalled: bool,
}

fn clock<G: WebGame>(args: G::Args, seed: Option<Shared>, own: bool) -> Result<Compared, String> {
    let mut worker = Worker::start::<G>(args.clone(), seed, own)?;
    let (mut world, shown) = world::<G>(args, None, (POINTS, 1.0))?;
    world.draw(1.0, false, &mut |_| {})?;
    world.session.wake();
    shown.take();
    let mut compared = Compared::default();
    for (n, at) in recorded().into_iter().enumerate() {
        let (browser, window) = match at {
            At::Frame(now) => {
                let before = worker.shell.next_tick();
                let browser = worker.callback(now)?;
                world.turn(ms(now))?;
                let drawn = shown.take().map(|f| digest(&exact_gpu_device::encode(&f)));
                let window = world.turned().map(|turn| (turn.phase, drawn));
                compared.frames += u64::from(matches!(browser, Some((_, Some(_)))));
                compared.undrawn += u64::from(matches!(browser, Some((_, None))));
                compared.unread += u64::from(browser.is_none());
                compared.stalled |= worker.shell.next_tick() - before == exact_game_session::CAP;
                (browser, window)
            }
            At::Hide | At::Show => {
                let hidden = matches!(at, At::Hide);
                worker.suspend(hidden)?;
                world.apply(Event::Suspend(hidden))?;
                (None, None)
            }
            At::Key(down) => {
                let kind = [InputKind::Released, InputKind::Pressed][usize::from(down)];
                let kind = kind("gust".into());
                worker.input(kind.clone())?;
                let at = Tick(world.sim().tick().0);
                let event = InputEvent {
                    at,
                    player: Player(0),
                    kind,
                };
                world.session.input(event)?;
                (None, None)
            }
        };
        let phases = [browser.map(|b| b.0), window.map(|w| w.0)];
        ensure!(
            phases[0] == phases[1],
            "at {at:?} (instant {n}) the browser's clock read phase {:?}, the window's {:?}",
            phases[0],
            phases[1]
        );
        let ticks = [worker.shell.next_tick(), world.sim().tick().0];
        ensure!(
            ticks[0] == ticks[1],
            "at {at:?} (instant {n}) the browser's clock has run {} ticks, the window's {}",
            ticks[0],
            ticks[1]
        );
        let drawn = [browser.and_then(|b| b.1), window.and_then(|w| w.1)];
        ensure!(
            drawn[0] == drawn[1],
            "at {at:?} (instant {n}) the browser drew {:?}, the window {:?}",
            drawn[0],
            drawn[1]
        );
    }
    Ok(compared)
}

/// The moving game through every instant, then the fixture at rest, which input
/// wakes: the same readings, phases, ticks and frames on both hosts.
fn clocks(seed: Option<Shared>, own: bool) -> Check {
    let moving = clock::<Sounding>(args(0), seed, own)?;
    ensure!(
        moving.frames > 500 && moving.undrawn > 0 && moving.stalled,
        "the moving game compared {moving:?}"
    );
    let resting = exact_game_web_fixture::Args {
        bodies: 16,
        rest: true,
        panic_at: 0,
    };
    let resting = clock::<Drift>(resting, seed, own)?;
    ensure!(
        resting.unread > 1000 && resting.undrawn > 0,
        "the game at rest compared {resting:?}"
    );
    Ok(())
}

#[test]
fn three_the_worker_gives_the_time_and_the_ticks_and_phases_are_the_windows() {
    clocks(None, false).unwrap();
}

#[test]
fn seeded_three_a_worker_that_adds_a_tick_of_its_own_is_refused() {
    refused(clocks(None, true), "the browser's clock has run");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_three_a_shell_that_drops_part_of_a_millisecond_is_refused() {
    refused(
        clocks(Some(Shared::TimeTruncated), false),
        "the browser's clock read phase",
    );
}

// 6. Delivery reaches the window's host.

/// The script: ticks, a hold and a rewind, a confirmation, a save and its load.
#[derive(Clone, Copy, Debug)]
enum Call {
    Tick,
    Hold,
    Rewind,
    Confirm,
    Save,
    Load,
}

fn script() -> Vec<Call> {
    let mut calls = vec![Call::Tick; 40];
    calls.extend([Call::Hold]);
    calls.extend([Call::Tick; 12]);
    calls.extend([Call::Rewind]);
    calls.extend([Call::Tick; 20]);
    calls.extend([Call::Confirm, Call::Save]);
    calls.extend([Call::Tick; 30]);
    calls.extend([Call::Load]);
    calls.extend([Call::Tick; 90]);
    calls
}

fn heard(early: bool) -> Check {
    let mut shell = shell::<Sounding>(args(0), None, Some((POINTS, 1.0)))?;
    let (mut world, _) = world::<Sounding>(args(0), None, (POINTS, 1.0))?;
    if early {
        world.session.seed_delivery(DeliverySeed::Early);
    }
    let sounds_of = |reader| {
        let mut sound = Sound::new(&sounds(), reader);
        sound.open(48_000);
        sound
    };
    let (mut browser, mut window) = (sounds_of(shell.reader()), sounds_of(world.reader()));
    // Readers that fall behind: they read once, at the end.
    let late: [Reader; 2] = [shell.reader(), world.reader()];
    let (mut saved, mut batches) = (vec![], 0);
    for (n, call) in script().into_iter().enumerate() {
        let (code, done) = match call {
            Call::Tick => (shell.advance(1), world.session.advance(1)),
            Call::Hold => (shell.hold(), world.session.hold()),
            Call::Rewind => (shell.rewind(), world.session.rewind()),
            Call::Confirm => (shell.confirm(), world.session.confirm()),
            Call::Save => {
                let code = shell.save();
                saved.clone_from(&shell.output);
                (code, world.session.save().map(drop))
            }
            Call::Load => {
                shell.bytes.clone_from(&saved);
                (shell.load(), world.session.load(&saved))
            }
        };
        ensure!(
            code == 0 && done.is_ok(),
            "{call:?}: {} / {done:?}",
            shell.message
        );
        ensure!(
            exact_game_web_sound::take_from(&mut browser, &mut shell) == 0,
            "{}",
            shell.message
        );
        let reader = window.reader().clone();
        world.read(&reader, &mut |sim, unread| window.take(sim, unread))?;
        ensure!(
            browser.output == window.output,
            "after call {n} ({call:?}) the window's reader took a batch of {} bytes where the \
             browser's took {}",
            window.output.len(),
            browser.output.len()
        );
        batches += u64::from(!browser.output.is_empty());
    }
    ensure!(batches > 100, "only {batches} batches were compared");
    let lost = [
        read_shell(&mut shell, &late[0])?,
        read_window(&mut world, &late[1])?,
    ];
    ensure!(
        lost[1].0 > 0 && lost[0] == lost[1],
        "a reader 64 behind was told {:?} on the window, {:?} on the browser",
        (lost[1].0, lost[1].1.len()),
        (lost[0].0, lost[0].1.len())
    );
    Ok(())
}

#[test]
fn six_the_window_reads_what_the_browser_reads_and_a_late_reader_is_told_its_loss() {
    heard(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_six_a_window_that_delivers_before_confirmation_is_refused() {
    refused(heard(true), "a reader 64 behind");
}

// A reader made before the first load learns of it.

/// What a take hands over: the entries and the history the world is now.
type Took = (Vec<exact_game_session::Entry>, u64);

fn took(
    take: impl FnOnce(&mut dyn FnMut(&exact_game_core::Sim, exact_game_session::Unread<'_>)),
) -> Took {
    let mut read = (vec![], u64::MAX);
    take(&mut |_, u| {
        read.0.extend(u.entries.iter().cloned());
        read.1 = u.history;
    });
    read
}

/// `make → reader → take → save → load → take`, with no advance between, on the
/// browser's shell (its reader made before or after the world) and on the
/// window's world: the second take is told the load began history 1.
fn first_load(seed: Option<Shared>) -> Check {
    let replaced = exact_game_session::Entry::Replaced { old: 0, new: 1 };
    for before in [false, true] {
        let mut shell = Shell::new(1, 0);
        let early = before.then(|| shell.reader());
        shell.bytes = data::encode(&args(0));
        shell.bytes.extend(SEED.to_le_bytes());
        ensure!(shell.make::<Sounding>() == 0, "{}", shell.message);
        #[cfg(debug_assertions)]
        {
            shell.shared().seed = seed;
        }
        let reader = early.unwrap_or_else(|| shell.reader());
        took(|f| {
            shell.take(&reader, f);
        });
        ensure!(shell.save() == 0, "{}", shell.message);
        shell.bytes = shell.output.clone();
        ensure!(shell.load() == 0, "{}", shell.message);
        let (entries, history) = took(|f| {
            shell.take(&reader, f);
        });
        ensure!(
            history == 1 && entries == [replaced.clone()],
            "the browser's reader made {} the world was told {entries:?} in history {history}",
            ["after", "before"][usize::from(before)]
        );
    }
    let (mut world, _) = world::<Sounding>(args(0), seed, (POINTS, 1.0))?;
    let reader = world.reader();
    took(|f| drop(world.read(&reader, f)));
    let saved = world.session.save()?;
    world.session.load(&saved)?;
    let (entries, history) = took(|f| drop(world.read(&reader, f)));
    ensure!(
        history == 1 && entries == [replaced],
        "the window's reader was told {entries:?} in history {history}"
    );
    Ok(())
}

#[test]
fn a_reader_made_before_the_first_load_is_told_of_it_on_both_hosts() {
    first_load(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_load_that_replaces_the_world_before_the_queue_learns_it_is_refused() {
    refused(first_load(Some(Shared::LateBind)), "was told []");
}

#[test]
fn a_reader_made_before_the_world_is_told_of_the_first_load() -> Check {
    let mut session = exact_game_session::Session::new(1, 0);
    let reader = session.reader();
    let made = Origin::of::<Sounding>(Sounding::identity(), data::encode(&args(0)), SEED, |_| {});
    session.make(|| Ok(made))?;
    took(|f| {
        session.take(&reader, f).expect("its reader");
    });
    let saved = session.save()?;
    session.load(&saved)?;
    let (entries, history) = took(|f| {
        session.take(&reader, f).expect("its reader");
    });
    let replaced = exact_game_session::Entry::Replaced { old: 0, new: 1 };
    ensure!(
        history == 1 && entries == [replaced],
        "the window's reader made before its world was told {entries:?} in history {history}"
    );
    Ok(())
}

// The window's own loop serves a consumer.

/// A window's time that only reads the instants a browser calls back at: a wait
/// that is not a poll moves it to the next, and after the last nothing is left.
struct Frames {
    at: Vec<Duration>,
    next: usize,
}

impl exact_game_native::Time for Frames {
    fn now(&mut self) -> Duration {
        self.at[self.next.saturating_sub(1)]
    }
    fn wait(&mut self, _: &mpsc::Receiver<Event>, wait: Duration) -> exact_game_native::Got {
        if wait.is_zero() {
            return Err(mpsc::RecvTimeoutError::Timeout);
        }
        self.next += 1;
        match self.next > self.at.len() {
            true => Err(mpsc::RecvTimeoutError::Disconnected),
            false => Err(mpsc::RecvTimeoutError::Timeout),
        }
    }
}

/// The sounding game through the window's own loop, `run_by`, with a consumer
/// that hears what leaves it, and through the browser's worker at the same
/// instants: the batches each hands its sound, in order. Without a consumer the
/// loop makes no reader at all.
fn keep_commands(output: &[u8], batches: &mut Vec<Batch>) {
    if output.is_empty() {
        return;
    }
    let batch = decode_audio(output).expect("the sound producer made a valid batch");
    if !batch.commands.is_empty() {
        batches.push(batch);
    }
}

fn served(seed: Option<exact_game_native::Seed>, delivery: Option<DeliverySeed>) -> Check {
    let instants: Vec<f64> = recorded()
        .into_iter()
        .filter_map(|at| match at {
            At::Frame(now) => Some(now),
            _ => None,
        })
        .collect();
    let mut worker = Worker::start::<Sounding>(args(0), None, false)?;
    let reader = worker.shell.reader();
    let (mut browser, mut heard) = (Sound::new(&sounds(), reader.clone()), vec![]);
    browser.open(48_000);
    ensure!(worker.shell.save() == 0, "{}", worker.shell.message);
    worker.shell.bytes = worker.shell.output.clone();
    ensure!(worker.shell.load() == 0, "{}", worker.shell.message);
    ensure!(worker.shell.hold() == 0, "{}", worker.shell.message);
    for &now in &instants {
        worker.callback(now)?;
        let code = worker.shell.take(&reader, &mut |sim, unread| {
            browser.take(sim, unread);
            keep_commands(&browser.output, &mut heard);
        });
        ensure!(code == 0, "{}", worker.shell.message);
    }
    let batches = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let (mut world, _) = world::<Sounding>(args(0), None, (POINTS, 1.0))?;
    world.draw(1.0, false, &mut |_| {})?;
    if let Some(seed) = delivery {
        world.session.seed_delivery(seed);
    }
    let reader = world.reader();
    let mut sound = Sound::new(&sounds(), reader.clone());
    sound.open(48_000);
    let saved = world.session.save()?;
    world.session.load(&saved)?;
    world.session.hold()?;
    let kept = batches.clone();
    // The loop may take extra turns of its own. A batch with no decoded command is
    // the only difference those turns may make.
    world.consume(
        reader,
        Box::new(move |sim: &Sim, unread: Unread<'_>| {
            sound.take(sim, unread);
            keep_commands(&sound.output, &mut kept.borrow_mut());
        }),
    );
    let at = instants.iter().map(|&now| ms(now)).collect();
    let (_events, rx) = mpsc::channel();
    let note = world.run_by(rx, Frames { at, next: 1 });
    ensure!(
        matches!(note, Note::Closed(_)),
        "the loop ended with {note:?}"
    );
    let window = batches.borrow();
    ensure!(
        heard.iter().any(|batch| {
            batch
                .commands
                .iter()
                .any(|command| command.kind == AudioKind::History)
        }),
        "the replacement made no history command"
    );
    ensure!(
        heard.iter().map(|b| b.commands.len()).sum::<usize>() >= 50 && *window == heard,
        "the window's loop handed its consumer {} command batches, the browser's worker {}; the first \
         that differs is {:?}",
        window.len(),
        heard.len(),
        window.iter().zip(&heard).position(|(w, b)| w != b)
    );
    // A loop with no consumer.
    let (bare, _) = both::world::<Sounding>(args(0), None, (POINTS, 1.0))?;
    let mut world = bare.seeded(seed);
    let at = instants.iter().take(60).map(|&now| ms(now)).collect();
    let (_events, rx) = mpsc::channel();
    world.run_by(rx, Frames { at, next: 1 });
    ensure!(
        !world.session.reading(),
        "a loop with no consumer made a reader"
    );
    Ok(())
}

#[test]
fn the_windows_loop_hands_its_consumer_the_batches_the_browser_gives() {
    let batches = served(None, None);
    batches.unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_loop_that_makes_a_reader_with_no_consumer_is_refused() {
    refused(
        served(Some(exact_game_native::Seed::QueueAlways), None),
        "made a reader",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_loop_whose_consumer_hears_before_confirmation_is_refused() {
    refused(
        served(None, Some(DeliverySeed::Early)),
        "the window's loop handed its consumer",
    );
}

#[test]
fn a_consumer_panic_poisons_and_stops_the_loop_once() {
    let (mut world, _) = world::<Sounding>(args(0), None, (POINTS, 1.0)).unwrap();
    let reader = world.reader();
    world.consume(
        reader,
        Box::new(|_: &Sim, _: Unread<'_>| panic!("consumer panic")),
    );
    let (_events, rx) = mpsc::channel();
    let at = recorded()
        .into_iter()
        .filter_map(|at| match at {
            At::Frame(now) => Some(ms(now)),
            _ => None,
        })
        .collect();
    let note = world.run_by(rx, Frames { at, next: 1 });
    assert!(
        matches!(&note, Note::Stopped(message) if message.starts_with("E0004: ") && message.contains("consumer panic")),
        "the loop ended with {note:?}"
    );
    assert!(
        world.session.poisoned(),
        "the consumer panic did not poison"
    );
    assert_eq!(
        world.session.save().unwrap_err().code,
        "E0001",
        "a later call did not see the poison"
    );
}
