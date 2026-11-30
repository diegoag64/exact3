//! A read of saved playback that keeps no library or curve data.

use crate::blend::{Blending, Fading};
use crate::play::{fraction, Mode, Playing, Run};
use crate::Library;

/// Saved state to resolve while presentation can read its library.
#[derive(Clone, Copy)]
pub enum Playback<'a> {
    /// One saved run.
    Playing(&'a Playing),
    /// The destination run and the fade saved beside it.
    Fading(&'a Playing, &'a Fading),
    /// A saved blend-space run, resolved against its library.
    Blending(&'a Blending),
}

/// One resolved clip, paired with presentation by id and length.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameClip {
    pub id: u64,
    /// The paired simulation length in whole ticks.
    pub length: u32,
    /// The resolved position in 16.16 ticks.
    pub position: u64,
    pub weight: f32,
}

/// Up to three resolved clips and their clocks, with no retained library.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameClips {
    entries: [FrameClip; 3],
    len: usize,
    clocks: [Clock; 3],
    fade: Option<Fading>,
    blend: Option<(u128, u128, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Clock {
    run: Run,
    rate: i32,
    mode: Mode,
}

impl Clock {
    #[inline]
    fn of(p: &Playing) -> Self {
        Self {
            run: Run {
                pos: u64::from(p.phase()),
                back: p.back(),
                crossed: p.done(),
            },
            rate: p.rate(),
            mode: p.mode(),
        }
    }
}

impl FrameClips {
    /// Reads the clips a saved state names. Refuses the same missing clips,
    /// invalid positions and invalid blend parameters as its named sampler.
    pub fn read<'a>(library: &Library, state: impl Into<Playback<'a>>) -> Self {
        let state = state.into();
        let sample = match state {
            Playback::Playing(p) => p.sample(library, 0.0),
            Playback::Fading(p, f) => f.sample(library, p, 0.0),
            Playback::Blending(b) => b.sample(library, 0.0),
        };
        let mut out = Self {
            entries: [FrameClip::default(); 3],
            len: 0,
            clocks: [Clock {
                run: Run::at(0),
                rate: 0,
                mode: Mode::Once,
            }; 3],
            fade: None,
            blend: None,
        };
        for (clip, position, weight) in sample.entries_fixed() {
            out.entries[out.len] = FrameClip {
                id: clip.id().0,
                length: clip.length(),
                position,
                weight,
            };
            out.len += 1;
        }
        match state {
            Playback::Playing(p) => out.clocks[0] = Clock::of(p),
            Playback::Fading(p, f) if f.done() => out.clocks[0] = Clock::of(p),
            Playback::Fading(p, f) => {
                out.clocks[0] = Clock::of(&f.from);
                out.clocks[1] = Clock::of(p);
                out.fade = Some(*f);
            }
            Playback::Blending(b) => {
                let mix = b.mix(library).expect("sample checked the blend");
                let (s0, s1) = b.span(&mix, 1 << 16, library.seed());
                out.blend = Some((s0, (s1 - s0) >> 16, mix.den));
                for (n, i) in mix.weights.each().enumerate() {
                    out.clocks[n] = Clock {
                        run: b.run_of(&mix, mix.clips[i], s0, library.seed()),
                        rate: b.rate(),
                        mode: b.mode(),
                    };
                }
            }
        }
        out
    }

    /// Resolves positions with the tick's loop, direction and ping-pong rules.
    /// Phase advances by its 16.16 fraction of the saved rate. A blend keeps
    /// its weighted clock's remainder; a fade evaluates its easing at elapsed
    /// ticks plus phase. Clip ids, lengths and blend-space weights stay fixed.
    pub fn at(&self, phase: impl Into<f32>) -> impl Iterator<Item = FrameClip> {
        let phase = phase.into();
        let mut entries = self.entries;
        for (i, e) in entries.iter_mut().enumerate().take(self.len) {
            let c = self.clocks[i];
            let end = u64::from(e.length) << 16;
            let part = fraction(phase);
            let distance = match self.blend {
                Some((s0, step, den)) => {
                    let place = |s| (((s * u128::from(end)) >> 32) / u128::from(den)) as u64;
                    place(s0 + step * u128::from(part)) - place(s0)
                }
                None => (part * u64::from(c.rate.unsigned_abs())) >> 16,
            };
            e.position = c
                .run
                .after(end, c.mode, c.rate >= 0, u128::from(distance))
                .pos;
            if let Some(f) = self.fade {
                e.weight = f.weights_at(phase)[i];
            }
        }
        entries.into_iter().take(self.len)
    }

    /// Whether another displayed phase can advance a run or an unfinished fade.
    #[inline]
    pub fn moving(&self) -> bool {
        self.fade.is_some_and(|f| !f.done())
            || self.clocks[..self.len].iter().enumerate().any(|(i, c)| {
                c.rate != 0
                    && !c
                        .run
                        .done(u64::from(self.entries[i].length) << 16, c.mode, c.rate >= 0)
            })
    }
}
