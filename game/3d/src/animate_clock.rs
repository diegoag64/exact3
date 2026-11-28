//! Playback clocks bracketing the same ticks as an owner's pose.

use exact_game_clips::FrameClips;
use exact_game_core::Tick;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ClockPair {
    current: FrameClips,
    previous: Option<FrameClips>,
    tick: Tick,
}

impl ClockPair {
    pub fn new(current: FrameClips, tick: Tick) -> Self {
        Self {
            current,
            previous: None,
            tick,
        }
    }

    pub fn set(&mut self, current: FrameClips, tick: Tick, restart: bool) {
        if restart || tick < self.tick {
            *self = Self::new(current, tick);
            return;
        }
        if tick != self.tick {
            self.previous = Some(self.current);
        }
        self.current = current;
        self.tick = tick;
    }

    pub fn states(&self) -> [FrameClips; 2] {
        [self.previous.unwrap_or(self.current), self.current]
    }

    pub fn turn(&mut self, tick: Tick) -> bool {
        if tick <= self.tick {
            return false;
        }
        let changed = self.active();
        self.previous = Some(self.current);
        self.tick = tick;
        changed
    }

    pub fn active(&self) -> bool {
        self.current.moving() || self.moving()
    }

    pub fn at(&self, phase: f32) -> (FrameClips, f32, usize) {
        match self.previous {
            Some(previous) if phase < 1.0 => (previous, phase, 0),
            _ => (self.current, 0.0, 1),
        }
    }

    pub fn moving(&self) -> bool {
        self.previous
            .is_some_and(|p| p.moving() || p != self.current)
    }

    pub fn phase_key(&self, phase: f32) -> u32 {
        if self.moving() {
            phase.to_bits()
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_clips::{
        Blending, Clip, ClipId, Fading, Library, Mode, Playback, Playing, Space, SpaceId,
    };
    use exact_game_core::Curve;

    fn bits(clocks: FrameClips, phase: f32) -> Vec<(u64, u32, u64, u32)> {
        clocks
            .at(phase)
            .map(|e| (e.id, e.length, e.position, e.weight.to_bits()))
            .collect()
    }

    fn check(pair: &ClockPair, previous: FrameClips, current: FrameClips) {
        for phase in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let (clock, fraction, _) = pair.at(phase);
            let expected = if phase < 1.0 {
                bits(previous, phase)
            } else {
                bits(current, 0.0)
            };
            assert_eq!(bits(clock, fraction), expected);
        }
    }

    #[test]
    fn every_mode_fade_and_blend_has_the_current_ticks_exact_endpoint() {
        let library = Library::new(
            [("a", 3), ("b", 7)]
                .map(|(name, length)| Clip::build(name, length).finish().unwrap())
                .to_vec(),
            vec![Space::line(
                "mix",
                &[(0.0, ClipId::of("a")), (1.0, ClipId::of("b"))],
            )],
        )
        .unwrap();
        for mode in [Mode::Once, Mode::Loop, Mode::PingPong] {
            for rate in [-262145, -65536, 0, 32769, 65536, 524288] {
                let mut playing = Playing::new(ClipId::of("a"), mode);
                playing.seek(32768);
                playing.set_rate(rate);
                let mut blend = Blending::new(SpaceId::of("mix"), [0.3, 0.0]);
                blend.set_mode(mode);
                blend.set_rate(rate);
                let mut fade = Fading {
                    from: Playing::new(ClipId::of("b"), mode),
                    elapsed: 0,
                    ticks: 4,
                    ease: Curve::EaseInOut,
                };
                for tick in 0..8 {
                    let previous = [
                        Playback::Playing(&playing),
                        Playback::Fading(&playing, &fade),
                        Playback::Blending(&blend),
                    ]
                    .map(|p| FrameClips::read(&library, p));
                    playing.step(&library, &mut Vec::new());
                    blend.step(&library, &mut Vec::new());
                    if !fade.done() {
                        fade.from.step(&library, &mut Vec::new());
                        fade.elapsed += 1;
                    }
                    let current = [
                        Playback::Playing(&playing),
                        Playback::Fading(&playing, &fade),
                        Playback::Blending(&blend),
                    ]
                    .map(|p| FrameClips::read(&library, p));
                    for (previous, current) in previous.into_iter().zip(current) {
                        let mut pair = ClockPair::new(previous, Tick(tick));
                        pair.set(current, Tick(tick + 1), false);
                        check(&pair, previous, current);
                    }
                }
            }
        }
    }

    #[test]
    fn a_replaced_clip_and_a_started_fade_keep_the_previous_interval() {
        let library = Library::new(
            ["a", "b"]
                .map(|name| Clip::build(name, 4).finish().unwrap())
                .to_vec(),
            vec![],
        )
        .unwrap();
        let old = Playing::new(ClipId::of("a"), Mode::Loop);
        let new = Playing::new(ClipId::of("b"), Mode::Loop);
        let fade = Fading {
            from: old,
            elapsed: 0,
            ticks: 4,
            ease: Curve::Linear,
        };
        let previous = FrameClips::read(&library, Playback::Playing(&old));
        for state in [Playback::Playing(&new), Playback::Fading(&new, &fade)] {
            let current = FrameClips::read(&library, state);
            let mut pair = ClockPair::new(previous, Tick(0));
            pair.set(current, Tick(1), false);
            check(&pair, previous, current);
        }
    }
}
