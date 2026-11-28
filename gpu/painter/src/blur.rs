//! A shadow's blur (HTML §4.12.5.1.18): the shape's coverage convolved with a
//! Gaussian of standard deviation σ, approximated as SVG's feGaussianBlur
//! does by three box blurs of width d = ⌊σ × 3√(2π) / 4 + 0.5⌋. For an odd d
//! the three are centred; for an even d the first two lean left and right by
//! half a pixel and the third, d + 1 wide, is centred. Below σ = 2, where a
//! box is too coarse, the coverage is convolved with the Gaussian itself,
//! each tap its pixel's integral, out to 3σ; at σ ≤ 0.5 the shape's own
//! coverage is kept where it is larger, as the pinned browser draws it. Only IEEE arithmetic and a
//! square root are used, so the bytes are the same on every platform.
use crate::*;

/// Samples one list's blurs may hold in total, charged before any is
/// rasterised: each sample is four bytes of scratch (8 MiB at most) and six
/// filter steps, or below σ = 2 one a tap, at most thirteen on each axis.
pub const BLUR_SAMPLES: u64 = 1 << 21;

/// The box width and the reach of a blur of deviation σ, if σ is finite and
/// the reach fits the painter's coordinates.
fn kernel(sigma: f32) -> Option<(i64, u32)> {
    if !(sigma.is_finite() && sigma >= 0. && sigma <= (1 << 20) as f32) {
        return None;
    }
    let d = (sigma * 3. * (2. * std::f32::consts::PI).sqrt() / 4. + 0.5).floor() as i64;
    Some((d, u32::try_from(3 * (d / 2 + 1)).ok()?))
}

/// The samples a blur of `path` by σ on a `width` × `height` canvas holds:
/// the path's box, grown by the reach, within the canvas grown by it. `None`
/// when σ is not a blur the painter can draw.
pub fn blur_samples(path: &Path, sigma: f32, width: u32, height: u32) -> Option<u64> {
    let (_, reach) = kernel(sigma)?;
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut grow = |p: Point, r: f32| {
        for k in 0..2 {
            lo[k] = lo[k].min(f64::from(p[k]) - f64::from(r));
            hi[k] = hi[k].max(f64::from(p[k]) + f64::from(r));
        }
    };
    // Curves lie within their control points; a quarter arc within its
    // radius of its centre.
    for v in path.verbs() {
        match *v {
            PathVerb::Move(p) | PathVerb::Line(p) => grow(p, 0.),
            PathVerb::Quad(a, b) => [a, b].into_iter().for_each(|p| grow(p, 0.)),
            PathVerb::Cubic(a, b, c) => [a, b, c].into_iter().for_each(|p| grow(p, 0.)),
            PathVerb::QuarterArc(o, a, b) => grow(o, a[0].hypot(a[1]).max(b[0].hypot(b[1]))),
            PathVerb::Close => {}
        }
    }
    if lo[0] > hi[0] {
        return Some(0);
    }
    let r = f64::from(reach);
    let mut area = 1u64;
    for (k, size) in [width, height].into_iter().enumerate() {
        let (min, max) = (-r, f64::from(size) + r);
        let a = (lo[k].floor().max(min) - r).max(min);
        let b = (hi[k].ceil().min(max) + r).min(max);
        area = area.checked_mul((b - a).max(0.) as u64)?;
    }
    Some(area)
}

/// erf(x) for x ≥ 0 to within 3e-7 (the Handbook of Mathematical
/// Functions, formula 7.1.28), from products and one quotient alone.
fn erf(x: f64) -> f64 {
    let a = [
        0.070_523_078_4,
        0.042_282_012_3,
        0.009_270_527_2,
        0.000_152_014_3,
        0.000_276_567_2,
        0.000_043_063_8,
    ];
    let p = 1. + x * (a[0] + x * (a[1] + x * (a[2] + x * (a[3] + x * (a[4] + x * a[5])))));
    let p2 = p * p;
    let p4 = p2 * p2;
    let p8 = p4 * p4;
    1. - 1. / (p8 * p8)
}

/// The taps of a Gaussian of deviation σ over pixels −r ..= r, each the
/// Gaussian's integral over its pixel, normalised to sum to one.
fn taps(sigma: f32) -> Vec<f32> {
    let r = (3. * sigma).ceil() as i64;
    let phi = |x: f64| {
        0.5 * (1. + erf(x.abs() / (std::f64::consts::SQRT_2 * f64::from(sigma))) * x.signum())
    };
    let w: Vec<f64> = (-r..=r)
        .map(|k| phi(k as f64 + 0.5) - phi(k as f64 - 0.5))
        .collect();
    let sum: f64 = w.iter().sum();
    w.iter().map(|w| (w / sum) as f32).collect()
}

/// One Gaussian pass along a line: each output the taps' weighted sum of
/// its neighbours, counting a filter step a tap.
fn gauss_pass(
    v: &mut [f32],
    line: &mut Vec<f32>,
    (base, stride, len): (usize, usize, usize),
    taps: &[f32],
    steps: &mut u64,
) {
    line.clear();
    line.extend((0..len).map(|i| v[base + i * stride]));
    let r = taps.len() / 2;
    for out in 0..len {
        let mut sum = 0f32;
        for (k, w) in taps.iter().enumerate() {
            if let Some(&c) = (out + k).checked_sub(r).and_then(|i| line.get(i)) {
                sum += c * w;
            }
            if cfg!(debug_assertions) {
                *steps += 1;
            }
        }
        v[base + out * stride] = sum;
    }
}

/// One box blur along a line of `len` samples at `stride`, its window
/// `out − left ..= out + right`, counting a filter step a sample.
#[allow(clippy::too_many_arguments)]
pub(crate) fn box_pass(
    v: &mut [f32],
    line: &mut Vec<f32>,
    base: usize,
    stride: usize,
    len: usize,
    (left, right): (i64, i64),
    steps: &mut u64,
) {
    line.clear();
    line.extend((0..len).map(|i| v[base + i * stride]));
    let size = (left + right + 1) as f32;
    let mut sum = 0f32;
    for i in 0..len as i64 + right {
        if i < len as i64 {
            sum += line[i as usize];
        }
        let out = i - right;
        if out >= 0 {
            if out - left > 0 {
                sum -= line[(out - left - 1) as usize];
            }
            v[base + out as usize * stride] = sum / size;
            if cfg!(debug_assertions) {
                *steps += 1;
            }
        }
    }
}

/// The path's coverage blurred by σ, within the canvas. Coverage off the
/// canvas within the blur's reach still blurs onto it. σ is one
/// [`blur_samples`] accepted.
pub(crate) fn blur(
    path: &Path,
    rule: FillRule,
    sigma: f32,
    width: u32,
    height: u32,
) -> SparseStripMask {
    let (d, r) = kernel(sigma).expect("a blur charged by blur_samples");
    let reach = i64::from(r);
    let shifted = Transform::translate(r as f32, r as f32);
    let mask = &rasterize(path, rule, shifted, width + 2 * r, height + 2 * r);
    let (width, height) = (width + 2 * r, height + 2 * r);
    if sigma <= 0. || mask.spans.is_empty() {
        return crop_back(mask, r, width - 2 * r, height - 2 * r);
    }
    let (mut x0, mut x1, mut y0, mut y1) = (i64::MAX, 0, i64::MAX, 0);
    for s in &mask.spans {
        x0 = x0.min(i64::from(s.x));
        x1 = x1.max(i64::from(s.end()));
        y0 = y0.min(i64::from(s.y));
        y1 = y1.max(i64::from(s.y) + 1);
    }
    let (x0, y0) = ((x0 - reach).max(0), (y0 - reach).max(0));
    let (x1, y1) = (
        (x1 + reach).min(width.into()),
        (y1 + reach).min(height.into()),
    );
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut v = vec![0f32; w * h];
    for s in &mask.spans {
        for x in s.x..s.end() {
            v[(i64::from(s.y) - y0) as usize * w + (i64::from(x) - x0) as usize] =
                f32::from(s.at(x)) / 255.;
        }
    }
    // Each pass: (left reach, right reach) of one box.
    let passes = if d % 2 == 1 {
        [(d / 2, d / 2); 3]
    } else {
        [(d / 2, d / 2 - 1), (d / 2 - 1, d / 2), (d / 2, d / 2)]
    };
    let (mut line, mut steps) = (vec![], 0);
    // Measured against the pinned browser: below σ = 2 it follows the
    // Gaussian, and at σ ≤ 0.5 leaves the shape's own coverage whole.
    let gauss = (sigma < 2.).then(|| taps(sigma));
    for (stride, count, len) in [(1, h, w), (w, w, h)] {
        for k in 0..count {
            let base = if stride == 1 { k * w } else { k };
            match &gauss {
                Some(taps) => gauss_pass(&mut v, &mut line, (base, stride, len), taps, &mut steps),
                None => {
                    for &pass in &passes {
                        box_pass(&mut v, &mut line, base, stride, len, pass, &mut steps);
                    }
                }
            }
        }
    }
    if sigma <= 0.5 {
        for s in &mask.spans {
            for x in s.x..s.end() {
                let i = (i64::from(s.y) - y0) as usize * w + (i64::from(x) - x0) as usize;
                v[i] = v[i].max(f32::from(s.at(x)) / 255.);
            }
        }
    }
    let mut out = SparseStripMask::default();
    for y in 0..h {
        for x in 0..w {
            let q = (v[y * w + x].clamp(0., 1.) * 255.).round() as u8;
            out.run((x0 + x as i64) as u32, (y0 + y as i64) as u32, 1, q);
        }
    }
    let mut out = crop_back(&out, r, width - 2 * r, height - 2 * r);
    out.stats.blur_samples = steps;
    out
}

/// A mask on the canvas grown by `r` on each side, back on the canvas.
fn crop_back(m: &SparseStripMask, r: u32, width: u32, height: u32) -> SparseStripMask {
    let mut out = SparseStripMask::default();
    for s in &m.spans {
        let (a, b) = (s.x.max(r), s.end().min(r + width));
        if s.y < r || s.y >= r + height || a >= b {
            continue;
        }
        for x in a..b {
            out.run(x - r, s.y - r, 1, s.at(x));
        }
    }
    out
}
