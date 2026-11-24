//! Check 3, the callback is quiet: after a warm-up, a thousand callbacks of mixed
//! sizes neither allocate nor free on the device's thread, and wait on nothing the
//! world's thread holds; nor do the callbacks through a burst of the largest batch
//! the queue admits, and through an output lost, closing while it is still asked
//! for frames, and opened again. The world's thread holds its side of the queue for
//! the whole test and makes a batch a tick as the device's time passes. The
//! allocator counts the calls each thread makes, so the harness's own do not count.
mod common;

use common::*;
use exact_game_audio::PLAY;
use exact_game_core::Outbound;
use exact_game_native::{Consume, World};
use exact_game_native_sound::{Count, Counts, Event, Recorder, Seed, ROOM};
use exact_game_session::{Entry, Unread};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

thread_local! {
    static CALLS: Cell<[u64; 2]> = const { Cell::new([0; 2]) };
}

struct Counting;

fn count(at: usize) {
    CALLS.with(|c| {
        let mut calls = c.get();
        calls[at] += 1;
        c.set(calls);
    });
}

// SAFETY: every call is passed to the system allocator unchanged, so the caller's
// obligations and what is returned are the system allocator's; the count is a
// thread-local cell with a constant initializer, which itself allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(0);
        // SAFETY: as above.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(1);
        // SAFETY: `ptr` came from the system allocator with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(0);
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The allocations and the frees this thread asked for.
fn calls() -> [u64; 2] {
    CALLS.with(Cell::get)
}

/// Asks `recorder` for frames as a device's thread does, and adds what the
/// callback allocated and freed to `used`.
fn quietly(recorder: &Recorder, frames: usize, used: &Cell<[u64; 2]>) {
    let before = calls();
    recorder.call(frames, &mut |_| {});
    let (now, [a, f]) = (calls(), used.get());
    used.set([a + now[0] - before[0], f + now[1] - before[1]]);
}

/// The sizes a device asks for, mixed.
const SIZES: [usize; 5] = [64, 128, 441, 512, 1024];
const RATE: u64 = 48_000;
/// Plays the burst's batch holds: near the most commands the queue admits.
const BURST: u64 = ROOM - 64;
/// A hang's watchdog, and nothing else.
const WATCHDOG: Duration = Duration::from_secs(60);

/// What the device's thread asks of the world's, between callbacks.
enum Asked {
    /// Run this many ticks at once and hand what they made as one batch.
    Burst(u64),
    /// Hand a batch, lose the output, and take that: the output closes with the
    /// batch queued and an open waits.
    Lose,
    /// Complete the open waiting.
    Complete,
}

fn is_play(entry: &Entry) -> bool {
    matches!(entry, Entry::Out { out: Outbound::Cue(cue), .. } if cue.key.kind == PLAY.id)
}

/// What a run read: allocations and frees in a thousand callbacks after the
/// warm-up, and through the burst, the loss and the reopen; ticks the player
/// made again played.
#[derive(Debug)]
struct Quiet {
    steady: [u64; 2],
    burst: [u64; 2],
    reopened: [u64; 2],
    ticks: u64,
}

fn quiet(seed: Option<Seed>) -> Result<Quiet, String> {
    let recorder = Recorder::new(Some(stereo(RATE as u32)));
    let [done, made, turns] = [(); 3].map(|_| Arc::new(AtomicU64::new(0)));
    let (ready, counts) = mpsc::channel();
    let (ask, asked) = mpsc::channel();
    let side = {
        let (recorder, done, made, turns) =
            (recorder.clone(), done.clone(), made.clone(), turns.clone());
        std::thread::spawn(move || -> Result<(), String> {
            let mut world = world()?;
            let reader = world.reader();
            let mut heard = heard_by(reader.clone(), &recorder, false);
            heard.seed = seed;
            let counts = heard.counts();
            let _ = ready.send(counts.clone());
            // A play delivered, kept to be delivered again in a burst.
            let mut play = None;
            let mut take = |world: &mut World, n: u64, burst: u64| -> Result<(), String> {
                world.session.advance(n)?;
                world.read(&reader, &mut |s, u| {
                    if play.is_none() {
                        play = u.entries.iter().find(|e| is_play(e)).cloned();
                    }
                    let mut entries = u.entries.to_vec();
                    entries.extend((0..burst).filter_map(|_| play.clone()));
                    drop(heard.take(
                        s,
                        Unread {
                            entries: &entries,
                            ..u
                        },
                    ));
                })
            };
            // A tick for each tick's frames the device asked, ahead by the delay and
            // the largest block.
            while done.load(Relaxed) == 0 {
                match asked.try_recv() {
                    Ok(Asked::Burst(n)) => take(&mut world, 1, n)?,
                    Ok(Asked::Lose) => {
                        take(&mut world, 1, 0)?;
                        recorder.tape().deferred = true;
                        recorder.lose(Some(stereo(RATE as u32)));
                        take(&mut world, 1, 0)?;
                    }
                    Ok(Asked::Complete) => {
                        recorder.complete();
                        recorder.tape().deferred = false;
                    }
                    Err(_) => {}
                }
                let asked = counts.callbacks()[1];
                if world.sim().tick().0 * 800 < asked + 1600 + 1024 {
                    take(&mut world, 1, 0)?;
                }
                made.store(world.sim().tick().0, Relaxed);
                turns.fetch_add(1, Relaxed);
                std::thread::yield_now();
            }
            Ok(())
        })
    };
    let counts: Arc<Counts> = counts.recv_timeout(WATCHDOG).map_err(|e| e.to_string())?;
    let started = Instant::now();
    // Waits outside a callback, for the world's thread.
    let wait = |until: &dyn Fn() -> bool| -> Result<(), String> {
        while !until() {
            ensure!(!side.is_finished(), "the world's thread ended");
            ensure!(started.elapsed() < WATCHDOG, "the world's thread hangs");
            std::thread::yield_now();
        }
        Ok(())
    };
    // The device's time, which the world keeps up with.
    let used = Cell::new([0; 2]);
    let call = |n: usize| -> Result<(), String> {
        let frames = SIZES[n % SIZES.len()];
        let asked = counts.callbacks()[1] + frames as u64;
        wait(&|| made.load(Relaxed) * 800 >= asked + 800)?;
        quietly(&recorder, frames, &used);
        Ok(())
    };
    // Asks the world's thread, and waits until a turn of its has done it.
    let tell = |what: Asked| -> Result<(), String> {
        let from = turns.load(Relaxed);
        ask.send(what).map_err(|e| e.to_string())?;
        wait(&|| turns.load(Relaxed) >= from + 2)
    };
    // Warm-up: a period of the script and some, so every buffer has grown.
    let mut n = 0;
    while counts.callbacks()[1] < 11 * RATE {
        call(n)?;
        n += 1;
    }
    used.set([0; 2]);
    for i in 0..1000 {
        call(i * 3 + 1)?;
    }
    let steady = used.replace([0; 2]);
    let handed = counts.event(Event::Handed);
    tell(Asked::Burst(BURST))?;
    for i in 0..1000 {
        call(i * 7 + 2)?;
    }
    let burst = used.replace([0; 2]);
    let largest = counts.largest();
    ensure!(
        largest * 2 > ROOM
            && counts.event(Event::Full) == 0
            && counts.event(Event::Handed) > handed,
        "the burst's batch held {largest} commands, of the {ROOM} the queue admits"
    );
    tell(Asked::Lose)?;
    // The output closed and is asked for frames; its callback takes what is queued.
    for i in 0..20 {
        quietly(&recorder, SIZES[i % SIZES.len()], &used);
    }
    tell(Asked::Complete)?;
    for i in 0..300 {
        call(i * 3)?;
    }
    let reopened = used.get();
    done.store(1, Relaxed);
    side.join().map_err(|_| "the world's thread panicked")??;
    let refusals = counts.player(Count::Refusals);
    ensure!(refusals == 0, "the player refused {refusals} times");
    let reopens = counts.event(Event::Reopened);
    ensure!(reopens == 1, "the output was opened again {reopens} times");
    let ticks = counts.player(Count::Ticks);
    Ok(Quiet {
        steady,
        burst,
        reopened,
        ticks,
    })
}

#[test]
fn three_callbacks_neither_allocate_nor_free_through_a_burst_and_a_reopen() -> Check {
    let q = quiet(None)?;
    println!("{q:?}");
    ensure!(
        q.steady == [0, 0] && q.burst == [0, 0] && q.reopened == [0, 0] && q.ticks > 100,
        "callbacks allocated and freed: {q:?}"
    );
    Ok(())
}

#[cfg(debug_assertions)]
fn refused(seed: Seed, why: impl Fn(&Quiet) -> bool) -> Check {
    let q = quiet(Some(seed))?;
    println!("refused: {seed:?}: callbacks allocated and freed {q:?}");
    ensure!(why(&q), "the seeded callbacks read {q:?}");
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn seeded_three_a_vec_made_in_the_callback_is_refused() -> Check {
    refused(Seed::Allocates, |q| q.steady[0] >= 1000)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_three_storage_that_grows_in_a_burst_is_refused() -> Check {
    refused(Seed::Grows, |q| q.steady[0] == 0 && q.burst[0] > 0)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_three_a_return_queue_dropped_early_is_refused() -> Check {
    refused(Seed::FreesClosing, |q| {
        q.burst == [0, 0] && q.reopened[1] > 0
    })
}
