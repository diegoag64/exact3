//! An output's life, through the window's world: what an output tells belongs to
//! the open that asked (3), wakes a world at rest (4); a suspended game is silent
//! whether or not its output can pause (5); teardown does not wait on an open that
//! has not returned (6); a player's refusal reaches the game once (7). Each
//! `seeded_` test is a failure a check refuses.
mod common;

use common::*;
use exact_game_audio::Audio;
use exact_game_native::{Consume, Event, Got, Note, Time, Wake, World};
use exact_game_native_sound::{
    Count, Counts, Event as Counted, Format, Lost, Make, Output, Platform, Recorder, Seed, System,
    Told,
};
use exact_game_web_sounding::{Args, Sounding};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A hang's watchdog, and nothing else.
const WATCHDOG: Duration = Duration::from_secs(60);

#[cfg(debug_assertions)]
fn refused(check: Check, why: &str) {
    let error = check.expect_err("the seeded failure was not refused");
    println!("refused: {error}");
    assert!(error.contains(why), "refused for another reason: {error}");
}

// 3. A reply belongs to the open that asked for it.

/// The output opens at 48 kHz, and is lost before the world reads that open's
/// reply; it opens again at 44.1 kHz. The old reply is dropped, and the player
/// made at 44.1 kHz is handed batches at its rate.
fn stale(seed: Option<Seed>) -> Check {
    let mut world = common::world()?;
    let (recorder, counts) = heard(&mut world, Some(stereo(48_000)), false, seed);
    recorder.tape().deferred = true;
    let mut paced = Paced::new(vec![], &recorder, 48_000, 1.0);
    let mut now = Duration::from_secs(1);
    turns(&mut world, &mut paced, &mut now, 1, true)?;
    recorder.lose(Some(stereo(44_100)));
    // The world reads the loss and opens again; then the first open's reply comes.
    turns(&mut world, &mut paced, &mut now, 1, true)?;
    recorder.complete();
    recorder.tape().deferred = false;
    paced.per_second = 44_100.0;
    turns(&mut world, &mut paced, &mut now, 240, true)?;
    let [reopened, refusals, ticks] = [
        counts.event(Counted::Reopened),
        counts.player(Count::Refusals),
        counts.player(Count::Ticks),
    ];
    ensure!(
        reopened == 1 && refusals == 0 && ticks > 200 && counts.format() == [44_100, 2],
        "an output lost before its reply was read: opened again {reopened} times at {:?}; its player refused {refusals} and played {ticks} ticks",
        counts.format()
    );
    Ok(())
}

#[test]
fn three_a_reply_to_an_earlier_open_is_dropped() -> Check {
    stale(None)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_three_a_reply_taken_whatever_open_it_answers_is_refused() {
    refused(stale(Some(Seed::Untagged)), "its player refused");
}

// 4. The world is told when its output opens or is lost, even at rest.

/// The window's time for a world that rests: a finite wait passes at once, and a
/// wait at rest tells `rested` and waits for an event.
struct Resting {
    now: Duration,
    rested: Sender<u64>,
    turns: u64,
}

impl Time for Resting {
    fn now(&mut self) -> Duration {
        self.now
    }
    fn wait(&mut self, events: &Receiver<Event>, wait: Duration) -> Got {
        self.turns += 1;
        if let Ok(event) = events.try_recv() {
            return Ok(event);
        }
        if self.turns > 100_000 {
            return Err(RecvTimeoutError::Disconnected);
        }
        if wait < Duration::from_secs(3600) {
            self.now += wait;
            return Err(RecvTimeoutError::Timeout);
        }
        let _ = self.rested.send(self.turns);
        events.recv_timeout(WATCHDOG)
    }
}

/// A sounding world that comes to rest, heard on `recorder`, woken by its output.
/// At its first rest `act` runs, then the world is closed; what it counted.
fn at_rest(
    recorder: &Recorder,
    seed: Option<Seed>,
    act: fn(&Recorder),
) -> Result<Arc<Counts>, String> {
    // A paused world changes nothing, so its view wants no frame and it rests.
    let args = Args {
        bodies: 4,
        paused: true,
        ..Args::default()
    };
    let start = exact_game_native::Start::<Sounding>::new(exact_game_web_sounding::IDENTITY, args);
    let mut session = start.session(None)?;
    session.attach(exact_game_native::VIEW, [160.0, 120.0], 1.0)?;
    let mut world = World::new(session, exact_game_native::Bindings::new(), Box::new(()))?;
    let reader = world.reader();
    let mut heard = heard_by(reader.clone(), recorder, false);
    heard.seed = seed;
    let counts = heard.counts();
    let (events, rx) = mpsc::channel();
    let events = Arc::new(events);
    heard.wake_by(Wake::new(&events));
    world.consume(reader, Box::new(heard));
    let (rested, rests) = mpsc::channel();
    let acting = {
        let (recorder, events) = (recorder.clone(), events.clone());
        std::thread::spawn(move || {
            let rested = rests.recv_timeout(WATCHDOG).is_ok();
            if rested {
                act(&recorder);
            }
            let _ = events.send(Event::Close);
            rested
        })
    };
    let time = Resting {
        now: Duration::from_secs(1),
        rested,
        turns: 0,
    };
    let note = world.run_by(rx, time);
    let rested = acting.join().map_err(|_| "the acting thread panicked")?;
    ensure!(rested, "the world did not come to rest: {note:?}");
    ensure!(matches!(note, Note::Closed(_)), "the loop ended {note:?}");
    Ok(counts)
}

/// The open completes while the world rests: the world hears of it and hands a
/// batch, with no other event.
fn opens_at_rest(seed: Option<Seed>) -> Check {
    let recorder = Recorder::new(Some(stereo(48_000)));
    recorder.tape().deferred = true;
    let counts = at_rest(&recorder, seed, |r| r.complete())?;
    let handed = counts.event(Counted::Handed);
    ensure!(
        handed > 0,
        "an output that opened while the world rested was handed {handed} batches"
    );
    Ok(())
}

/// The output is lost while the world rests: the world hears of it, opens it
/// again and hands the new one a batch.
fn lost_at_rest(seed: Option<Seed>) -> Check {
    let recorder = Recorder::new(Some(stereo(48_000)));
    let lose = |r: &Recorder| r.lose(Some(stereo(44_100)));
    let counts = at_rest(&recorder, seed, lose)?;
    let reopened = counts.event(Counted::Reopened);
    let format = counts.format();
    ensure!(
        reopened == 1 && format == [44_100, 2],
        "an output lost while the world rested was opened again {reopened} times, at {format:?}"
    );
    Ok(())
}

#[test]
fn four_an_output_that_opens_or_is_lost_wakes_a_world_at_rest() -> Check {
    opens_at_rest(None)?;
    lost_at_rest(None)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_four_an_output_that_wakes_nothing_is_refused() {
    refused(opens_at_rest(Some(Seed::Unwoken)), "was handed 0 batches");
    refused(
        lost_at_rest(Some(Seed::Unwoken)),
        "was opened again 0 times",
    );
}

// 5. A suspended game is silent whether or not the device can pause.

/// The window suspended for two seconds and back, the output asked for frames all
/// along: it wrote silence while away and the player did not move; it is heard after.
fn suspended(world: &mut World, paced: &mut Paced, counts: &Counts, now: &mut Duration) -> Check {
    world.apply(Event::Suspend(true))?;
    paced.recorder.complete();
    paced.keep = true;
    turns(world, paced, now, 1, true)?;
    let read = || [Count::Next, Count::Frames].map(|c| counts.player(c));
    let (before, callbacks) = (read(), counts.callbacks()[0]);
    turns(world, paced, now, 119, true)?;
    let away = std::mem::take(&mut paced.samples);
    let (after, asked) = (read(), counts.callbacks()[0] - callbacks);
    world.apply(Event::Suspend(false))?;
    turns(world, paced, now, 120, true)?;
    let loud = |samples: &[f32]| samples.iter().filter(|s| **s != 0.0).count();
    let (heard, back) = (loud(&away), loud(&paced.samples));
    ensure!(
        before == after && asked > 100 && heard == 0 && back > 1000,
        "suspended, the output was asked {asked} times and wrote {heard} samples that are not silence; the player moved from {before:?} to {after:?}; {back} samples were heard after"
    );
    Ok(())
}

/// An output that cannot pause; and an open that completes while suspended.
fn silent(seed: Option<Seed>) -> Check {
    for opens in [false, true] {
        let mut world = common::world()?;
        let (recorder, counts) = heard(&mut world, Some(stereo(48_000)), false, seed);
        recorder.tape().pausable = false;
        let mut paced = Paced::new(vec![], &recorder, 48_000, 1.0);
        let mut now = Duration::from_secs(1);
        turns(&mut world, &mut paced, &mut now, 120, true)?;
        if opens {
            // The output is lost before the window is suspended, and opens while it is.
            recorder.tape().deferred = true;
            recorder.lose(Some(stereo(48_000)));
            while counts.event(Counted::Reopened) == 0 && now < Duration::from_secs(10) {
                turns(&mut world, &mut paced, &mut now, 1, true)?;
            }
        }
        suspended(&mut world, &mut paced, &counts, &mut now)?;
    }
    Ok(())
}

#[test]
fn five_a_suspended_game_is_silent_whether_or_not_the_output_can_pause() -> Check {
    silent(None)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_five_a_callback_that_plays_on_while_suspended_is_refused() {
    refused(silent(Some(Seed::Unsuspended)), "suspended, the output");
}

/// A platform whose open waits at a gate, whose pause is refused, and whose
/// stream tells when it is closed.
struct Gated {
    entered: Sender<()>,
    gate: Receiver<()>,
    closed: Arc<AtomicU64>,
}

struct Closes(Arc<AtomicU64>);

impl Drop for Closes {
    fn drop(&mut self) {
        self.0.fetch_add(1, SeqCst);
    }
}

impl Platform for Gated {
    type Stream = Closes;
    fn start(&mut self, make: Make, _: Lost) -> Result<(Closes, Format), String> {
        drop(make);
        let _ = self.entered.send(());
        let _ = self.gate.recv();
        Ok((Closes(self.closed.clone()), stereo(48_000)))
    }
    fn pause(&mut self, _: &Closes, _: bool) -> Result<(), String> {
        Err("this output cannot pause".into())
    }
}

/// A system output on the gated platform, its gate, and what counts its closes.
fn gated() -> (System<Gated>, Receiver<()>, Sender<()>, Arc<AtomicU64>) {
    let ((entered, entering), (open, gate)) = (mpsc::channel(), mpsc::channel());
    let closed = Arc::new(AtomicU64::new(0));
    let platform = Gated {
        entered,
        gate,
        closed: closed.clone(),
    };
    (System::new(platform), entering, open, closed)
}

fn unused() -> Make {
    Box::new(|_| Err("not made".into()))
}

/// What the system output tells, waited for.
fn told(system: &mut System<Gated>) -> Result<(u64, Told), String> {
    let started = Instant::now();
    loop {
        if let Some(told) = system.told() {
            return Ok(told);
        }
        ensure!(started.elapsed() < WATCHDOG, "the output told nothing");
        std::thread::yield_now();
    }
}

/// A stream that cannot pause is closed when the window is suspended, and told
/// lost before what the open after it tells.
fn closes_unpaused(seed: Option<Seed>) -> Check {
    let (mut system, _, open, closed) = gated();
    system.seed = seed;
    open.send(()).map_err(|e| e.to_string())?;
    system.open(1, unused());
    let opened = told(&mut system)?;
    ensure!(
        opened == (1, Told::Opened(Ok(stereo(48_000)))),
        "{opened:?}"
    );
    system.pause(true);
    open.send(()).map_err(|e| e.to_string())?;
    system.open(2, unused());
    let mut said = vec![told(&mut system)?];
    if said[0].0 == 1 {
        said.push(told(&mut system)?);
    }
    let reopened = (2, Told::Opened(Ok(stereo(48_000))));
    ensure!(
        said == [(1, Told::Lost), reopened] && closed.load(SeqCst) == 1,
        "suspended, a stream that could not pause: the output told {said:?}"
    );
    Ok(())
}

#[test]
fn five_a_stream_that_cannot_pause_is_closed() -> Check {
    closes_unpaused(None)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_five_a_stream_that_cannot_pause_kept_is_refused() {
    refused(
        closes_unpaused(Some(Seed::PauseKept)),
        "the output told [(2,",
    );
}

// 6. Closing never waits on an open that has not returned.

/// The output's open is held at a gate when the world's side ends: teardown
/// returns while it is held, and what the open gets when let go is closed.
fn teardown(seed: Option<Seed>) -> Check {
    let (mut system, entering, open, closed) = gated();
    system.seed = seed;
    let waits = system.waits();
    system.open(1, unused());
    entering.recv_timeout(WATCHDOG).map_err(|e| e.to_string())?;
    let ending = std::thread::spawn(move || drop(system));
    let started = Instant::now();
    while !ending.is_finished() && waits.load(SeqCst) == 0 {
        ensure!(started.elapsed() < WATCHDOG, "teardown hangs");
        std::thread::yield_now();
    }
    let (returned, waited) = (ending.is_finished(), waits.load(SeqCst));
    open.send(()).map_err(|e| e.to_string())?;
    ending.join().map_err(|_| "teardown panicked")?;
    while closed.load(SeqCst) == 0 {
        ensure!(
            started.elapsed() < WATCHDOG,
            "the stream the open got was not closed"
        );
        std::thread::yield_now();
    }
    ensure!(
        returned && waited == 0,
        "teardown waited {waited} times for an open held at its gate"
    );
    Ok(())
}

#[test]
fn six_teardown_does_not_wait_for_an_open_that_has_not_returned() -> Check {
    teardown(None)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_six_teardown_that_joins_the_open_is_refused() {
    refused(teardown(Some(Seed::Joins)), "teardown waited 1 times");
}

// 7. A player's refusal reaches the game once.

/// The game's sounds are not registered: the first cue makes the player refuse
/// and fall silent, and `take` returns the refusal's sentence once.
fn refusal(seed: Option<Seed>) -> Check {
    let mut world = common::world()?;
    let (recorder, reader) = (Recorder::new(Some(stereo(48_000))), world.reader());
    let mut heard = exact_game_native_sound::Heard::new(
        &Audio::new(),
        reader.clone(),
        Box::new(recorder.clone()),
    );
    heard.seed = seed;
    let counts = heard.counts();
    let mut notes = vec![];
    for _ in 0..300 {
        world.session.advance(1)?;
        world.read(&reader, &mut |s, u| notes.extend(heard.take(s, u)))?;
        recorder.call(800, &mut |_| {});
    }
    let (refusals, silenced) = (
        counts.player(Count::Refusals),
        counts.event(Counted::Silenced),
    );
    ensure!(
        refusals > 0 && silenced == 1 && notes.len() == 1 && notes[0].contains("fell silent"),
        "a player refused {refusals} times; the game was told {notes:?}"
    );
    println!("{}", notes[0]);
    Ok(())
}

#[test]
fn seven_a_players_refusal_reaches_the_game_once() -> Check {
    refusal(None)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_seven_a_refusal_kept_on_the_audio_thread_is_refused() {
    refused(refusal(Some(Seed::RefusalDropped)), "the game was told []");
}
