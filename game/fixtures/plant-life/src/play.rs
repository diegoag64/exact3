//! A played session from an empty garden to an expanded one: the five market
//! orders, a refill at the barrel, harvests of the regrowth while the garden is
//! closed and brought forward, and the expansion. It is data, so a scenario, the
//! architectures' drive and a measurement run the same play.

use crate::balance::{seconds, HZ};
use crate::garden::TILE;
use crate::gardener::{ACCEL, BRAKE, SPEED};
use crate::Command;

/// One step of play, as a scenario's step means it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    /// Pressed and released before one tick.
    Tap(&'static str),
    /// Held for this many ticks, and released before the next.
    Hold(&'static str, u64),
    /// A command, and the tick that applies it.
    Send(Command),
    /// Ticks with nothing given.
    Wait(u64),
}

/// Ticks a walk from rest takes to reach its speed, and to stop from it.
pub const START_TICKS: u64 = (SPEED * HZ as f32 / ACCEL) as u64;
pub const STOP_TICKS: u64 = (SPEED * HZ as f32 / BRAKE) as u64;

/// Ticks a way is held, from rest, to walk `plots` plots, ending there once it has
/// stopped [`STOP_TICKS`] after its release. At speed a plot takes `TILE × HZ /
/// SPEED` ticks; speeding up covers `(START_TICKS − 1) / 2` ticks' less ground, and
/// braking `(STOP_TICKS − 1) / 2` ticks' more.
pub const fn walk_ticks(plots: u64) -> u64 {
    plots * (TILE * HZ as f32 / SPEED) as u64 + (START_TICKS - STOP_TICKS) / 2
}

/// Ticks a walk of one plot is held.
pub const ONE_PLOT: u64 = walk_ticks(1);

fn tap(play: &mut Vec<Play>, action: &'static str) {
    play.push(Play::Tap(action));
}

fn walk(play: &mut Vec<Play>, way: &'static str, plots: u64) {
    play.push(Play::Hold(way, walk_ticks(plots)));
    play.push(Play::Wait(STOP_TICKS));
}

/// Grows one market order's crop on the gardener's plot, watered, and delivers it.
fn order(play: &mut Vec<Play>, kind: u8, grow_s: u64, fruit_s: u64) {
    play.push(Play::Send(Command::Buy(kind)));
    tap(play, "act");
    tap(play, "water");
    play.push(Play::Wait(seconds(grow_s) * 3 / 4 + seconds(fruit_s) + 10));
    tap(play, "act");
    play.push(Play::Send(Command::Deliver));
}

/// The played session.
pub fn session() -> Vec<Play> {
    let mut play = Vec::new();
    // The carrot in hand, watered, on the first plot.
    tap(&mut play, "act");
    tap(&mut play, "water");
    play.push(Play::Wait(seconds(15) + 10));
    tap(&mut play, "act");
    play.push(Play::Send(Command::Deliver));
    order(&mut play, 1, 40, 30);
    // The can is down to its last dose: refill at the barrel, two plots west.
    walk(&mut play, "west", 1);
    tap(&mut play, "refill");
    walk(&mut play, "east", 2);
    order(&mut play, 2, 60, 40);
    walk(&mut play, "east", 1);
    order(&mut play, 3, 90, 60);
    walk(&mut play, "east", 1);
    order(&mut play, 4, 120, 80);
    // Closed for a while, four times: bring the garden forward, harvest and sell.
    for _ in 0..4 {
        play.push(Play::Send(Command::Away(seconds(80))));
        play.push(Play::Wait(2));
        play.push(Play::Send(Command::HarvestAll));
        play.push(Play::Send(Command::SellAll));
        play.push(Play::Wait(2));
    }
    play.push(Play::Send(Command::Expand));
    play.push(Play::Wait(2));
    play
}
