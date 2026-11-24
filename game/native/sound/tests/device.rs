//! Check 6, a real device, where there is one: the default output opens, plays
//! 200 ms of the sounding game through the window's turns, and closes; the test
//! reports the rate, the buffer, the callbacks and the latency a listener gets.
//! With no output it reports itself not run, by name.
//!
//! It is ignored by default, because it opens the machine's sound output and is
//! heard: run it with `cargo test -p exact-game-native-sound --test device -- --ignored
//! --nocapture`.
mod common;

use common::*;
use exact_game_native_sound::{Count, Cpal, Event, Heard, System, DELAY};
use exact_game_web_sounding::sounds;
use std::time::{Duration, Instant};

/// A hang's watchdog, and nothing else.
const WATCHDOG: Duration = Duration::from_secs(60);

#[test]
#[ignore = "opens the machine's sound output and plays 200 ms"]
fn six_a_real_device_plays_200_ms_of_the_sounding_game() -> Check {
    let mut world = world()?;
    let reader = world.reader();
    let heard = Heard::new(&sounds(), reader.clone(), Box::new(System::new(Cpal)));
    let counts = heard.counts();
    world.consume(reader, Box::new(heard));
    let (start, mut first) = (Instant::now(), None);
    while first.is_none_or(|at: Instant| at.elapsed() < Duration::from_millis(200)) {
        ensure!(start.elapsed() < WATCHDOG, "the output did not open");
        world.turn(start.elapsed() + Duration::from_secs(1))?;
        if counts.event(Event::Refused) > 0 {
            println!("not run: six_a_real_device_plays_200_ms_of_the_sounding_game: no output");
            return Ok(());
        }
        first = first.or((counts.callbacks()[0] > 0).then(Instant::now));
        std::thread::sleep(Duration::from_millis(4));
    }
    let opening = first.map_or(0.0, |at| (at - start).as_secs_f64() * 1e3);
    drop(world);
    let ([callbacks, frames, largest], [rate, channels]) = (counts.callbacks(), counts.format());
    let (ticks, latency) = (counts.player(Count::Ticks), counts.latency() as f64 / 1e6);
    let (buffer, delay) = (
        largest as f64 / rate as f64 * 1e3,
        DELAY as f64 * 1e3 / 60.0,
    );
    println!(
        "the default output: {rate} Hz, {channels} channels, opened {opening:.0} ms after the first turn; {callbacks} callbacks of {largest} frames at most ({buffer:.1} ms), {frames} frames, {ticks} ticks played; its own latency {latency:.1} ms. A listener hears a tick {:.1} ms after it ran: the delay of {DELAY} ticks ({delay:.1} ms), the buffer and the output's latency",
        delay + buffer + latency
    );
    ensure!(
        callbacks > 0 && ticks > 0,
        "the output was asked {callbacks} times for {frames} frames and played {ticks} ticks"
    );
    Ok(())
}
