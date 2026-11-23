//! Blends that keep moving: a crossfade between two runs, and blend spaces.

use crate::clip::{Clip, ClipError};
use crate::library::{ClipId, Library, SpaceId};
use crate::play::{self, fraction, travel, Crossed, Mode, Playing, Run, ONE};
use crate::sample::Sampled;
use crate::{seeded, Seeded};
use exact_game_core::math::Vec3;
use exact_game_core::{Data, Entity, World};

/// How a crossfade's weight moves from the first run to the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
#[data(name = "clips.Ease")]
pub enum Ease {
    Linear,
    In,
    Out,
    InOut,
}

impl Ease {
    /// The second run's weight a fraction `t` of the way through a fade.
    pub fn at(self, t: f32) -> f32 {
        match self {
            Ease::Linear => t,
            Ease::In => t * t,
            Ease::Out => t * (2.0 - t),
            Ease::InOut => t * t * (3.0 - 2.0 * t),
        }
    }
}

/// A crossfade, saved beside the [`Playing`] it fades to: the run it fades from, and
/// how far the fade is. Both runs advance through it. A finished fade stays, and
/// [`crate::advance`] no longer writes it.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "clips.Fading")]
pub struct Fading {
    pub from: Playing,
    pub elapsed: u32,
    pub ticks: u32,
    pub ease: Ease,
}

impl Fading {
    pub fn done(&self) -> bool {
        self.elapsed >= self.ticks
    }

    fn weights_at(&self, phase: f32) -> [f32; 2] {
        let t = match self.done() {
            true => 1.0,
            false => ((self.elapsed as f32 + phase) / self.ticks as f32).min(1.0),
        };
        let to = self.ease.at(t);
        [1.0 - to, to]
    }

    /// The weights of the run faded from and the run faded to, summing to one.
    pub fn weights(&self) -> [f32; 2] {
        self.weights_at(0.0)
    }

    /// The fade as presentation sees it between this tick and the next, `phase` of
    /// the way: both runs by their weights. `to` is the entity's `Playing`.
    pub fn sample<'l>(&self, library: &'l Library, to: &Playing, phase: f32) -> Sampled<'l> {
        let clip = library.clip(to.clip());
        let second = (clip, to.ahead(clip, phase));
        if self.done() {
            return Sampled::one(second.0, second.1, library.seed());
        }
        let [a, b] = self.weights_at(phase);
        let from = library.clip(self.from.clip());
        let first = (from, self.from.ahead(from, phase), a);
        Sampled::of(&[first, (second.0, second.1, b)], library.seed())
    }
}

/// Starts a crossfade on an entity from its [`Playing`] to `to`, over `ticks` ticks.
/// A fade already running is replaced, from the run it was fading to.
///
/// # Panics
/// When the entity has no `Playing`.
#[track_caller]
pub fn fade(w: &mut World, entity: Entity, to: Playing, ticks: u32, ease: Ease) {
    let from = w
        .get::<Playing>(entity)
        .map(|p| *p)
        .unwrap_or_else(|| crate::refusal::fade_missing(entity.index, entity.generation));
    let elapsed = 0;
    let fading = Fading {
        from,
        elapsed,
        ticks,
        ease,
    };
    w.insert(entity, fading);
    w.insert(entity, to);
}

/// A blend space's clips run as one, saved: the space, the parameter, how far through
/// a cycle the blend is, its rate in ticks a tick (16.16) of a cycle, and its mode. Zero
/// is its start; a fraction of exactly one is its end, where a loop stands on its seam
/// until it travels past.
///
/// A cycle is as long as its clips' lengths weighted, divided by the weights' sum, each
/// weight taken to the nearest 2^-32. Where it is through a cycle is exact: a fraction
/// in 2^-32 of one and a remainder of a 2^-32, kept as a numerator over the weighted
/// length it was counted in. A tick adds the rate's share of a cycle, and every clip,
/// the winning clip (the heaviest; the first of the heaviest) too, moves to where that
/// fraction of its own length is. Its markers and its stepping values are the
/// winner's, so a blend of one clip, or of one clip twice, crosses what a [`Playing`]
/// of that clip crosses.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "clips.Blending")]
pub struct Blending {
    pub space: SpaceId,
    pub param: [f32; 2],
    fraction: u64,
    /// The remainder past `fraction`, in `1/over` of a 2^-32.
    rest: u64,
    over: u64,
    rate: i32,
    mode: Mode,
    back: bool,
    crossed: bool,
}

/// A whole cycle of a blend's fraction.
const CYCLE: u64 = 1 << 32;

/// Up to three clips and their weights: never negative, and summing to one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    pub clips: [ClipId; 3],
    pub weights: [f32; 3],
}

impl Weights {
    /// The place of the winning clip: the heaviest, and the first of the heaviest.
    pub fn winner(&self) -> usize {
        (1..3).fold(0, |h, i| {
            if self.weights[i] > self.weights[h] {
                i
            } else {
                h
            }
        })
    }

    /// The places of the clips that weigh anything.
    fn each(&self) -> impl Iterator<Item = usize> + '_ {
        (0..3).filter(|i| self.weights[*i] > 0.0)
    }
}

/// A blend's weights and its clips; the weights in 2^-32, summed, and the clips'
/// lengths weighted by them, `den`. Its clock counts in `1/den` of a 2^-32 of a cycle,
/// in which a tick's step is whole and a cycle is `den` times 2^32.
struct Mix<'l> {
    weights: Weights,
    clips: [&'l Clip; 3],
    sum: u64,
    den: u64,
}

impl Mix<'_> {
    fn cycle(&self) -> u128 {
        u128::from(CYCLE) * u128::from(self.den)
    }

    /// Where a clip of `end` is at the clock's unfolded travel `s`.
    fn place(&self, end: u64, s: u128) -> u64 {
        (((s * u128::from(end)) >> 32) / u128::from(self.den)) as u64
    }
}

/// Travel unfolded into laps (a loop) or legs (a ping-pong), folded back to where it
/// is along its direction of travel, whether it is coming back, and whether a once
/// run reached its end: as [`crate::play`]'s runs do.
fn fold(s: u128, end: u128, mode: Mode) -> (u128, bool, bool) {
    match mode {
        Mode::Once => (s.min(end), false, s >= end),
        Mode::Loop => ((s - 1) % end + 1, false, false),
        Mode::PingPong => match (s - 1) % (2 * end) + 1 {
            r if r <= end => (r, false, false),
            r => (2 * end - r, true, false),
        },
    }
}

impl Blending {
    /// A blend from its start, at one tick a tick, looping.
    pub fn new(space: SpaceId, param: [f32; 2]) -> Blending {
        Blending {
            space,
            param,
            fraction: 0,
            rest: 0,
            over: 0,
            rate: ONE,
            mode: Mode::Loop,
            back: false,
            crossed: false,
        }
    }

    /// How far through a cycle it is, in 2^-32 of one: at most one.
    pub fn fraction(&self) -> u64 {
        self.fraction
    }

    pub fn rate(&self) -> i32 {
        self.rate
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Moves the blend to a fraction of its cycle, at most one (2^32), crossing no
    /// marker on the way; the next tick starts there and crosses what is there.
    pub fn seek(&mut self, fraction: u64) {
        (self.fraction, self.rest, self.crossed) = (fraction, 0, false);
    }

    /// Sets the rate from the next tick on, as [`Playing::set_rate`] does.
    pub fn set_rate(&mut self, rate: i32) {
        self.rate = rate;
    }

    /// Sets what the blend does at its ends from the next tick on, as
    /// [`Playing::set_mode`] does.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.back &= mode == Mode::PingPong;
    }

    fn mix<'l>(&self, library: &'l Library) -> Result<Mix<'l>, ClipError> {
        let weights = library.weights(self.space, self.param)?;
        let clips = [
            library.clip(weights.clips[0]),
            library.clip(weights.clips[1]),
            library.clip(weights.clips[2]),
        ];
        // A weight of at most one to the nearest 2^-32, halves up: both steps are exact
        // in `f64`, and the cast takes the integer below.
        let part = |w: f32| (f64::from(w) * CYCLE as f64 + 0.5) as u64;
        let parts = [
            part(weights.weights[0]),
            part(weights.weights[1]),
            part(weights.weights[2]),
        ];
        let den = parts[0] * u64::from(clips[0].length())
            + parts[1] * u64::from(clips[1].length())
            + parts[2] * u64::from(clips[2].length());
        Ok(Mix {
            weights,
            clips,
            sum: parts[0] + parts[1] + parts[2],
            den,
        })
    }

    /// Where it is through its cycle, in its clock's unit, its remainder taken from
    /// the weighted length it was counted in to `mix`'s.
    fn at(&self, mix: &Mix) -> u128 {
        let past = self.fraction > CYCLE || (self.fraction == CYCLE && self.rest > 0);
        if past {
            crate::refusal::blend_fraction(self.fraction, CYCLE);
        }
        let rest = match self.over == mix.den {
            true => u128::from(self.rest),
            false => u128::from(self.rest) * u128::from(mix.den) / u128::from(self.over.max(1)),
        };
        u128::from(self.fraction) * u128::from(mix.den) + rest
    }

    /// The clock's travel over `part` (of 2^16) of a tick, unfolded along its rate (into
    /// laps or legs): from where it is to where the rate's share of a cycle takes it.
    fn span(&self, mix: &Mix, part: u64, seeded: Seeded) -> (u128, u128) {
        let (end, ahead) = (mix.cycle(), self.rate >= 0);
        let (pos, back) = (self.at(mix), self.back && self.mode == Mode::PingPong);
        let x = if ahead { pos } else { end - pos };
        let s0 = if back { 2 * end - x } else { x };
        if self.mode == Mode::Once && self.crossed && x == end {
            return (s0, s0);
        }
        let sum = match seeded!(seeded, Unsummed) {
            true => CYCLE,
            false => mix.sum,
        };
        let step = u128::from(self.rate.unsigned_abs()) * u128::from(sum) * u128::from(part);
        (s0, s0 + step)
    }

    /// A clip's run at the clock's unfolded travel `s`.
    fn run_of(&self, mix: &Mix, clip: &Clip, s: u128, seeded: Seeded) -> Run {
        let (end, ahead) = (clip.end(), self.rate >= 0);
        let at = mix.place(end, s);
        let (x, back) = match at > end {
            true => (2 * end - at, true),
            false => (at, false),
        };
        let pos = match seeded!(seeded, StartOnSeam) && s == 0 && ahead {
            true => end,
            false if ahead => x,
            false => end - x,
        };
        Run {
            pos,
            back,
            crossed: self.crossed,
        }
    }

    /// Moves the blend one tick, as [`crate::advance`] does: appends the index of each
    /// marker its winner crossed, in travel order, and returns its clips' root
    /// channels' change, weighted.
    ///
    /// # Panics
    /// When its parameter is not finite.
    pub fn step(&mut self, library: &Library, crossed: &mut Vec<u32>) -> Vec3 {
        let space = library.space(self.space);
        if !self.param.iter().all(|x| x.is_finite()) {
            crate::refusal::blend_param(space.name().to_owned(), self.param[0], self.param[1]);
        }
        let mix = self.mix(library).unwrap_or_else(|_| {
            crate::refusal::blend_param(space.name().to_owned(), self.param[0], self.param[1])
        });
        let moved = self.step_by(&mix, &mut |m| crossed.push(m), library.seed());
        moved.map_or(Vec3::ZERO, |m| m.0)
    }

    /// One tick: the winner's markers to `crossed`, and the root channels' change,
    /// weighted, with the name of a clip that has a root. `None` when it stands still.
    fn step_by<'l>(
        &mut self,
        mix: &Mix<'l>,
        crossed: &mut dyn FnMut(u32),
        seeded: Seeded,
    ) -> Option<(Vec3, Option<&'l str>)> {
        let (s0, s1) = self.span(mix, 1 << 16, seeded);
        if s1 == s0 {
            return None;
        }
        let (ahead, mode) = (self.rate >= 0, self.mode);
        let winner = mix.weights.winner();
        let (mut moved, mut rooted) = (Vec3::ZERO, None);
        for i in mix.weights.each() {
            let (clip, weight) = (mix.clips[i], mix.weights.weights[i]);
            let mut run = self.run_of(mix, clip, s0, seeded);
            let t = mix.place(clip.end(), s1) - mix.place(clip.end(), s0);
            let same = clip.id() == mix.clips[winner].id();
            let wins = i == winner || (seeded!(seeded, EveryWinner) && same);
            let crossed = if wins { Some(&mut *crossed) } else { None };
            moved += travel(clip, &mut run, t, (ahead, mode), crossed, seeded) * weight;
            rooted = rooted.or(clip.root().map(|_| clip.name()));
        }
        let end = mix.cycle();
        let (x, back, crossed) = fold(s1, end, mode);
        let pos = if ahead { x } else { end - x };
        let den = u128::from(mix.den);
        let rest = if seeded!(seeded, DropsRest) {
            0
        } else {
            pos % den
        };
        (self.fraction, self.rest, self.over) = ((pos / den) as u64, rest as u64, mix.den);
        (self.back, self.crossed) = (back, crossed);
        Some((moved, rooted))
    }

    /// The blend as presentation sees it between this tick and the next.
    ///
    /// # Panics
    /// When its parameter is not finite.
    pub fn sample<'l>(&self, library: &'l Library, phase: f32) -> Sampled<'l> {
        let space = library.space(self.space);
        if !self.param.iter().all(|x| x.is_finite()) {
            crate::refusal::blend_param(space.name().to_owned(), self.param[0], self.param[1]);
        }
        let mix = self.mix(library).unwrap_or_else(|_| {
            crate::refusal::blend_param(space.name().to_owned(), self.param[0], self.param[1])
        });
        let seeded = library.seed();
        let (s0, s1) = self.span(&mix, fraction(phase), seeded);
        let (mut entries, mut n) = ([(mix.clips[0], 0, 0.0); 3], 0);
        for i in mix.weights.each() {
            let clip = mix.clips[i];
            let t = mix.place(clip.end(), s1) - mix.place(clip.end(), s0);
            let mut pos = self.run_of(&mix, clip, s0, seeded);
            pos = pos.after(clip.end(), self.mode, self.rate >= 0, t);
            if seeded!(seeded, BlendByTime) {
                let f = fold(s1.max(1), mix.cycle(), self.mode).0 as f64 / mix.cycle() as f64;
                let time = f * mix.den as f64 / mix.sum as f64 * 65536.0;
                pos.pos = time as u64 % clip.end();
            }
            entries[n] = (clip, pos.pos, mix.weights.weights[i]);
            n += 1;
        }
        Sampled::of(&entries[..n], seeded)
    }
}

/// Moves every [`Blending`] one tick, appending its winner's markers.
pub(crate) fn advance(w: &World, library: &Library, out: &mut Vec<Crossed>) {
    let seeded = library.seed();
    w.query::<&mut Blending>()
        .for_each_entity(|e, mut blending| {
            let space = library.space(blending.space);
            if !blending.param.iter().all(|x| x.is_finite()) {
                crate::refusal::advance_blend_param(
                    e.index,
                    e.generation,
                    space.name().to_owned(),
                    blending.param[0],
                    blending.param[1],
                );
            }
            let mix = blending.mix(library).unwrap_or_else(|_| {
                crate::refusal::advance_blend_param(
                    e.index,
                    e.generation,
                    space.name().to_owned(),
                    blending.param[0],
                    blending.param[1],
                )
            });
            let clip = mix.weights.clips[mix.weights.winner()];
            let mut next = *blending;
            let crossed = &mut |marker| {
                out.push(Crossed {
                    entity: e,
                    clip,
                    marker,
                })
            };
            if let Some((moved, rooted)) = next.step_by(&mix, crossed, seeded) {
                *blending = next;
                play::walk(w, e, rooted, moved);
            }
        });
}
