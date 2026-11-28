//! Sampling: a clip, or a blend of up to three, at a time; and a cursor that runs a
//! clip for presentation and yields the markers between two of its samples.

use crate::clip::{blend, value_at, Clip, Value};
use crate::play::{fraction, travel, Mode, Run, ONE};
use crate::{Seeded, UNSEEDED};
use exact_game_core::Tick;

/// Up to three clips, each at a time and with a weight, read by channel. A
/// channel a clip lacks is blended from the clips that have it.
#[derive(Clone, Copy, Debug)]
pub struct Sampled<'c> {
    entries: [(&'c Clip, u64, f32); 3],
    len: usize,
    seeded: Seeded,
}

impl<'c> Sampled<'c> {
    pub(crate) fn one(clip: &'c Clip, pos: u64, seeded: Seeded) -> Sampled<'c> {
        Sampled::of(&[(clip, pos, 1.0)], seeded)
    }

    /// One to three clips, each at a position in 16.16 fixed point, with weights
    /// that sum to one.
    pub(crate) fn of(entries: &[(&'c Clip, u64, f32)], seeded: Seeded) -> Sampled<'c> {
        if entries.is_empty() {
            crate::refusal::sample_empty();
        }
        let mut all = [entries[0]; 3];
        all[..entries.len()].copy_from_slice(entries);
        Sampled {
            entries: all,
            len: entries.len(),
            seeded,
        }
    }

    /// Each clip, its time in ticks and its weight.
    pub fn entries(&self) -> impl Iterator<Item = (&'c Clip, f32, f32)> + '_ {
        let time = |(c, pos, w): &(&'c Clip, u64, f32)| (*c, *pos as f32 / ONE as f32, *w);
        self.entries[..self.len].iter().map(time)
    }

    /// Exact resolved positions, without converting 16.16 ticks through a float.
    /// Pair each clip's name and length with its model curve at registration.
    pub fn entries_fixed(&self) -> impl Iterator<Item = (&'c Clip, u64, f32)> + '_ {
        self.entries[..self.len].iter().copied()
    }

    /// A channel's value, blended: `None` when no clip has the channel. Where every
    /// clip's segment steps, the heaviest clip's value (the first of the heaviest); a
    /// rotation by the mean that ignores each one's sign; any other value by weight.
    ///
    /// # Panics
    /// When the channel holds another kind of value than `V`.
    #[track_caller]
    pub fn get<V: Value>(&self, channel: &str) -> Option<V> {
        self.packed(channel, V::KIND).map(V::unpack)
    }

    #[cfg_attr(all(target_arch = "wasm32", not(debug_assertions)), inline(never))]
    #[cfg_attr(not(all(target_arch = "wasm32", not(debug_assertions))), inline)]
    #[track_caller]
    fn packed(&self, channel: &str, kind: crate::Kind) -> Option<[f32; 4]> {
        let (mut values, mut n) = ([([0.0; 4], 0.0, false); 3], 0);
        for (clip, pos, weight) in &self.entries[..self.len] {
            let Some(c) = clip.channel(channel).filter(|_| *weight > 0.0) else {
                continue;
            };
            if c.kind != kind {
                crate::refusal::channel_kind(
                    channel.to_owned(),
                    clip.name().to_owned(),
                    c.kind.name(),
                    kind.name(),
                );
            }
            let (value, steps) = value_at(c, *pos, self.seeded);
            values[n] = (value, *weight, steps);
            n += 1;
        }
        (n > 0).then(|| blend(kind, &values[..n], self.seeded))
    }
}

/// A clip at `tick` ticks and `phase` of the next from its start, held at its first
/// and last keys past its ends.
pub fn sample(clip: &Clip, tick: u32, phase: f32) -> Sampled<'_> {
    let pos = (((tick as u64) << 16) + fraction(phase)).min(clip.end());
    Sampled::one(clip, pos, UNSEEDED)
}

/// [`sample`] with a seed.
#[cfg(debug_assertions)]
pub fn sample_seeded(clip: &Clip, tick: u32, phase: f32, seeded: Seeded) -> Sampled<'_> {
    let pos = (((tick as u64) << 16) + fraction(phase)).min(clip.end());
    Sampled::one(clip, pos, seeded)
}

/// A clip run by presentation: from a tick, at a rate, in a mode, from its start
/// along the rate (its end, for a negative rate). It is a value; nothing of it is
/// saved or seen by a tick, and it crosses the markers a [`crate::Playing`] of the
/// same rate and mode crosses over the same travel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub start: Tick,
    /// Ticks a tick, in 16.16 fixed point.
    pub rate: i32,
    pub mode: Mode,
}

impl Cursor {
    /// A looping run from `start` at one tick a tick.
    pub fn new(start: Tick) -> Cursor {
        Cursor {
            start,
            rate: ONE,
            mode: Mode::Loop,
        }
    }

    /// The distance travelled by a tick and a phase, nothing before the start, and
    /// where that leaves the run. The distance reaches 2^111. Where it fits in 64 bits
    /// (under 2^48 ticks at one tick a tick) the run moves by it; past that, by it
    /// folded into the clip's period, which leaves the run where it is.
    fn at(&self, clip: &Clip, (tick, phase): (Tick, f32)) -> (u128, Run) {
        let elapsed = match tick < self.start {
            true => 0,
            false => (u128::from(tick.0 - self.start.0) << 16) + u128::from(fraction(phase)),
        };
        let d = (elapsed * u128::from(self.rate.unsigned_abs())) >> 16;
        let end = clip.end();
        let along = match (u64::try_from(d), self.mode) {
            (Ok(d), _) => d,
            (Err(_), Mode::Once) => end,
            (Err(_), Mode::Loop) => fold(d, end),
            (Err(_), Mode::PingPong) => fold(d, 2 * end),
        };
        let start = Run::at(if self.rate < 0 { end } else { 0 });
        (d, start.after(end, self.mode, self.rate >= 0, along))
    }

    /// The clip as this run shows it at a tick and a phase.
    pub fn sample<'c>(&self, clip: &'c Clip, tick: Tick, phase: f32) -> Sampled<'c> {
        Sampled::one(clip, self.at(clip, (tick, phase)).1.pos, UNSEEDED)
    }

    /// Appends the markers this run crossed from one sample to a later one, in travel
    /// order.
    pub fn markers(&self, clip: &Clip, from: (Tick, f32), to: (Tick, f32), out: &mut Vec<u32>) {
        let ((a, mut run), (b, _)) = (self.at(clip, from), self.at(clip, to));
        if b > a {
            let how = (self.rate >= 0, self.mode);
            let out = &mut |m| out.push(m);
            let d = u64::try_from(b - a).unwrap_or(u64::MAX);
            travel(clip, &mut run, d, how, Some(out), UNSEEDED);
        }
    }
}

/// A distance past 64 bits, in `1..=period` and the same modulo `period`.
fn fold(d: u128, period: u64) -> u64 {
    ((d - 1) % u128::from(period)) as u64 + 1
}
