//! A render too large to allocate is refused, not a panic. One whose samples or
//! levels would pass 2^31 − 1 bytes in one buffer, all a buffer holds on a 32-bit
//! target, is refused by its size on every architecture; one within that whose
//! buffers cannot be allocated is refused by its allocation; and a refusal changes
//! nothing, so the mixer renders on as one that was never asked.
//!
//! This binary's allocator refuses every allocation past 64 MiB, as a memory that
//! is used up does, so a render within the size is seen to be refused by its
//! allocation without taking two gigabytes.
#![allow(clippy::result_large_err)] // a refusal holds its arguments in place

#[macro_use]
mod common;

use common::*;
use exact_game_audio::Fault as AudioFault;
use exact_game_audio::*;
use exact_game_core::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The most this binary's allocator hands out at once.
const CAP: usize = 64 << 20;

struct Capped;

// SAFETY: every call within the cap is passed to the system allocator unchanged; one
// past it returns null, which the `GlobalAlloc` contract allows for any request.
unsafe impl GlobalAlloc for Capped {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() > CAP {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller's contract for `alloc` is the system allocator's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from the system allocator, with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if size > CAP {
            return std::ptr::null_mut();
        }
        // SAFETY: `ptr` came from the system allocator, with this layout.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static CAPPED: Capped = Capped;

fn too_large(seed: Option<AudioFault>) -> Check {
    // Stated before the run: a render's samples take 8 bytes a frame and a tick is
    // 800 frames, so the last range within 2^31 − 1 bytes is ⌊(2^31 − 1) / 8 / 800⌋
    // ticks, 335,544; one tick more is refused by its size, and so is the 524,288
    // ticks a wasm32 buffer cannot hold. The last range within is refused by its
    // allocation here, and the caller's buffer keeps what it held.
    let last = i32::MAX as u64 / 8 / TICK;
    let (mut mixer, mut stream) = begun(seed);
    let (mut twin, mut twin_stream) = begun(None);
    let play = |tick, sound| {
        let voice = VoiceState {
            sound,
            bus: MUSIC,
            gain: Track::constant(0.5),
            pitch: Track::constant(1.0),
            place: None,
        };
        let key = VoiceKey::Instance(sound.0);
        AudioCommand::at(Tick(tick), AudioKind::Start { key, voice })
    };
    let commands = [play(1, DRONE), play(3, LEVEL)];
    mixer.push(&stream.batch(commands)).map_err(text)?;
    twin.push(&twin_stream.batch(commands)).map_err(text)?;
    let mut out = Rendered::default();
    mixer.render(Tick(0)..Tick(2), HZ, &mut out).map_err(text)?;
    rendered(&mut twin, 0..2)?;
    let kept = out.samples.clone();
    let cases = [
        (last + 1, "one tick past the size", "bytes in one buffer"),
        (
            524_288,
            "the range of the wasm32 panic",
            "bytes in one buffer",
        ),
        (
            last,
            "the last range within the size",
            "cannot be allocated",
        ),
    ];
    for (ticks, what, why) in cases {
        let range = Tick(2)..Tick(2 + ticks);
        let render = catch_unwind(AssertUnwindSafe(|| mixer.render(range, HZ, &mut out)));
        let text = match render {
            Err(_) => return Err(format!("{what} panicked")),
            Ok(Ok(())) => return Err(format!("{what} was rendered")),
            Ok(Err(refused)) => refused.to_string(),
        };
        ensure!(
            text.contains(why) && text.contains("render fewer ticks"),
            "{what} was refused for {text:?}, not {why:?}"
        );
        ensure!(
            out.samples == kept,
            "refusing {what} changed the caller's buffer"
        );
    }
    let after = |e| format!("after the refusals the mixer refused: {e}");
    let (mine, theirs) = (
        rendered(&mut mixer, 2..10).map_err(after)?,
        rendered(&mut twin, 2..10)?,
    );
    ensure!(
        same_bits(&mine.samples, &theirs.samples) && mine.sounds == theirs.sounds,
        "after the refusals the mixer rendered {:?}, not {:?}",
        mine.sounds,
        theirs.sounds
    );
    Ok(())
}

#[test]
fn a_render_too_large_to_allocate_is_refused_and_changes_nothing() {
    too_large(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_render_whose_bytes_are_not_counted_is_refused() {
    refused(
        too_large(Some(AudioFault::AnySize)),
        "one tick past the size was refused for",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_reservation_that_panics_is_refused() {
    refused(
        too_large(Some(AudioFault::PanicOnAlloc)),
        "the last range within the size panicked",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_refusal_that_moves_the_clock_is_refused() {
    refused(
        too_large(Some(AudioFault::RefusalMovesClock)),
        "the range of the wasm32 panic was refused for \"a render continues from tick",
    );
}
