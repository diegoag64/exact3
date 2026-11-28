//! Images a host supplies, and the shades that sample them for `drawImage`
//! and patterns (HTML §4.12.5.1.14 and §4.12.5.1.10).
use exact_canvas::geom::Matrix;
use exact_gpu_painter::Shade;
use std::sync::Arc;

/// Bytes of decoded pixels one canvas generation may hold, charged when the
/// host supplies an image and held until the context is dropped.
pub const IMAGE_BYTES: u64 = 1 << 26;

/// A decoded image the host supplies by its source: premultiplied RGBA8,
/// row by row.
#[derive(Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 4]>,
}

impl Image {
    /// Its bytes, if its dimensions are nonzero and match its pixels.
    pub(crate) fn bytes(&self) -> Option<u64> {
        let count = u64::from(self.width).checked_mul(u64::from(self.height))?;
        (count > 0 && self.pixels.len() as u64 == count).then(|| 4 * count)
    }
}

/// Which texels lie outside the sampled image: `drawImage` draws a pixel
/// whose centre maps strictly inside its source rectangle (left, top,
/// right, bottom), its taps clamped to the image's edge, as the pinned
/// browser does; a pattern repeats in the directions it names and is
/// transparent in the others.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Tiling {
    Clamp([f64; 4]),
    Repeat([bool; 2]),
}

/// An image sampled once a covered pixel at its centre, mapped by `map`
/// from device pixels to texels: the nearest texel, or the four nearest
/// weighted bilinearly when smoothing, then scaled by the global alpha.
#[derive(Debug)]
pub(crate) struct ImageShade {
    pub image: Arc<Image>,
    pub map: Matrix,
    pub tiling: Tiling,
    pub smooth: bool,
    pub alpha: f32,
}

impl ImageShade {
    fn texel(&self, i: f64, j: f64) -> [f32; 4] {
        let size = [self.image.width, self.image.height].map(f64::from);
        let [i, j] = match self.tiling {
            // A tap past a cropped source rectangle reads the image beside
            // it; one past the image reads its edge.
            Tiling::Clamp(_) => [i.clamp(0., size[0] - 1.), j.clamp(0., size[1] - 1.)],
            Tiling::Repeat(repeats) => {
                let mut at = [i, j];
                for k in 0..2 {
                    if repeats[k] {
                        at[k] = at[k].rem_euclid(size[k]).min(size[k] - 1.);
                    } else if !(0. ..size[k]).contains(&at[k]) {
                        return [0.; 4];
                    }
                }
                at
            }
        };
        // Both are within the image, whose pixel count was checked when the
        // host supplied it; a non-finite coordinate reads as transparent.
        let at = j as usize * self.image.width as usize + i as usize;
        self.image
            .pixels
            .get(at)
            .map_or([0.; 4], |p| p.map(|c| f32::from(c) / 255.))
    }
}

impl Shade for ImageShade {
    fn sample(&self, x: u32, y: u32) -> [f32; 4] {
        let (u, v) = self.map.apply(f64::from(x) + 0.5, f64::from(y) + 0.5);
        if let Tiling::Clamp([x0, y0, x1, y1]) = self.tiling
            && !(x0 < u && u < x1 && y0 < v && v < y1)
        {
            return [0.; 4];
        }
        let color = if self.smooth {
            let (u, v) = (u - 0.5, v - 0.5);
            let (i, j) = (u.floor(), v.floor());
            let (fx, fy) = ((u - i) as f32, (v - j) as f32);
            let [a, b, c, d] =
                [(i, j), (i + 1., j), (i, j + 1.), (i + 1., j + 1.)].map(|(i, j)| self.texel(i, j));
            std::array::from_fn(|k| {
                (a[k] * (1. - fx) + b[k] * fx) * (1. - fy) + (c[k] * (1. - fx) + d[k] * fx) * fy
            })
        } else {
            self.texel(u.floor(), v.floor())
        };
        color.map(|c| c * self.alpha)
    }
}
