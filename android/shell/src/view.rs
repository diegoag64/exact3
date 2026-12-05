/// Pixel distances in left, top, right, bottom order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Insets(pub [u32; 4]);

impl Insets {
    pub fn union(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i].max(other.0[i])))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawViewFacts {
    pub width_px: u32,
    pub height_px: u32,
    pub density: f32,
    pub status: Insets,
    pub navigation: Insets,
    pub caption: Insets,
    pub cutout: Insets,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewFacts {
    pub pixels: [u32; 2],
    pub density: f32,
    pub points: [f32; 2],
    /// In points, in left, top, right, bottom order.
    pub safe_area: [f32; 4],
}

pub(crate) fn valid_extent(pixels: [u32; 2]) -> bool {
    pixels.into_iter().all(|side| (1..=8192).contains(&side))
}

impl RawViewFacts {
    pub fn derive(self) -> Option<ViewFacts> {
        let density = self.density;
        if !density.is_finite() || density <= 0.0 {
            return None;
        }
        let pixels = [self.width_px, self.height_px];
        if !valid_extent(pixels) {
            return None;
        }
        let points = pixels.map(|side| side as f32 / density);
        if points.map(|side| f64::from((side * density).round())) != pixels.map(f64::from) {
            return None;
        }
        let safe_area = self
            .status
            .union(self.navigation)
            .union(self.caption)
            .union(self.cutout)
            .0
            .map(|px| px as f32 / density);
        if !safe_area.iter().all(|side| side.is_finite()) {
            return None;
        }
        Some(ViewFacts {
            pixels,
            density,
            points,
            safe_area,
        })
    }
}
