use super::{Refusal, ROUNDING_BIAS};

/// Logical extents and top/right/bottom/left safe insets in points, with pixels per point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewFacts {
    pub points: [f32; 2],
    pub scale: f32,
    pub safe: [f32; 4],
}

impl ViewFacts {
    /// Session target rule: positive finite points and scale, with each side
    /// (points × scale + 0.5) truncated in f32 arithmetic and within 1..=8192.
    pub fn pixels(self) -> Result<[u32; 2], Refusal> {
        let scaled = self.points.map(|p| (p * self.scale + ROUNDING_BIAS) as u32);
        if !self.scale.is_finite()
            || self.scale <= 0.
            || !self.points.iter().all(|p| p.is_finite() && *p > 0.)
            || !scaled.iter().all(|p| (1..=8192).contains(p))
            || !self.safe.iter().all(|s| s.is_finite() && *s >= 0.)
        {
            return Err(Refusal("supply finite positive view extents and scale, 1 to 8192 pixels per side and nonnegative insets".into()));
        }
        Ok(scaled)
    }
}
