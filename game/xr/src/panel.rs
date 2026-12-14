//! A physical panel in tracking space. UV starts at the upper left.
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct Panel {
    pub pose: XrPose,
    pub size: Vec2,
}
/// A cropped region of an sRGB texture with straight alpha. Row zero
/// contains the top of the page. Increment revision when the pixels change.
/// Pose changes alone do not require a new image.
#[derive(Clone, Copy)]
pub struct PageLayer<T> {
    pub panel: Panel,
    pub texture: T,
    pub revision: u64,
    /// Left, top, width and height in texture pixels.
    pub rect: [i32; 4],
    /// Draw below the projection. The game must leave a transparent opening.
    pub under: bool,
    /// The entire crop has alpha 1. The compositor can skip source-alpha blending.
    pub opaque: bool,
}

impl Panel {
    /// The first forward intersection, clipped to the front face.
    pub fn hit(&self, aim: XrPose) -> Option<(f32, Vec2)> {
        let inv = self.pose.rotation.inverse();
        let local = inv * (aim.position - self.pose.position);
        let dir = inv * aim.forward();
        if dir.z >= -1e-6 || local.z <= 0. || self.size.x <= 0. || self.size.y <= 0. {
            return None;
        }
        let distance = -local.z / dir.z;
        let p = local + dir * distance;
        let uv = Vec2::new(0.5 + p.x / self.size.x, 0.5 - p.y / self.size.y);
        ((0.0..=1.).contains(&uv.x) && (0.0..=1.).contains(&uv.y)).then_some((distance, uv))
    }
}

/// Panels keep a press through release, including a press that closes the panel.
#[derive(Default)]
pub struct Pointers {
    held: [bool; 2],
    captured: [bool; 2],
}
impl Pointers {
    pub fn route(
        &mut self,
        input: &mut XrInput,
        panels: &[Panel],
        mut on_hit: impl FnMut(XrHand, usize, Vec2, bool),
    ) {
        for hand in XrHand::BOTH {
            let i = hand.index();
            let c = input.hand_mut(hand);
            let down = c.active && c.down(XrButton::Trigger);
            let hit = if c.active && c.tracked {
                panels
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, p)| p.hit(c.aim).map(|(d, uv)| (idx, d, uv)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
            } else {
                None
            };
            let pressed = down && !self.held[i];
            if pressed {
                self.captured[i] = hit.is_some();
            }
            if let Some((idx, _, uv)) = hit {
                on_hit(hand, idx, uv, pressed);
                c.stick = Vec2::ZERO;
            }
            if self.captured[i] || hit.is_some() && !down {
                c.trigger = 0.;
                c.buttons &= !XrButton::Trigger.bit();
            }
            if !down {
                self.captured[i] = false;
            }
            self.held[i] = down;
        }
    }
}

/// Convert monotonic predicted display times to fixed ticks. Keep fractional
/// ticks across frames and drop the backlog after a long session interruption.
#[derive(Default)]
pub struct Clock {
    last: Option<i64>,
    fraction: u64,
}
impl Clock {
    /// Elapsed portion of the next simulation tick for presentation.
    pub fn fraction(&self) -> f32 {
        (self.fraction as f64 / 1_000_000_000.) as f32
    }
    pub fn steps(&mut self, now: i64, hz: u32) -> u64 {
        let Some(last) = self.last.replace(now) else {
            return 1;
        };
        let elapsed = now.saturating_sub(last).clamp(0, 50_000_000) as u64;
        self.fraction += elapsed * u64::from(hz);
        let ticks = self.fraction / 1_000_000_000;
        self.fraction %= 1_000_000_000;
        ticks
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;
    #[test]
    fn continuous_time_at_72_90_and_144_hz() {
        for refresh in [72, 90, 144] {
            let mut clock = Clock::default();
            let mut ticks = 0;
            for frame in 0..=refresh {
                let now = frame * 1_000_000_000 / refresh;
                ticks += clock.steps(now, 120);
                let displayed = (ticks - 1) as f64 + f64::from(clock.fraction());
                assert!((displayed - now as f64 * 120e-9).abs() < 1e-6);
            }
        }
    }
}
