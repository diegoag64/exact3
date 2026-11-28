//! Compositing and Blending Level 1's fourteen operators that read the
//! destination, in binary64 from unpremultiplied inputs, as the
//! specification writes them. Test-only, and it shares nothing with the
//! painter's shader or the adapter: it judges both.

/// The specification's `B(Cb, Cs)` for a separable mode, one channel.
fn separable(op: &str, cb: f64, cs: f64) -> f64 {
    let multiply = |b: f64, s: f64| b * s;
    let screen = |b: f64, s: f64| b + s - b * s;
    let hard_light = |b: f64, s: f64| match s <= 0.5 {
        true => multiply(b, 2. * s),
        false => screen(b, 2. * s - 1.),
    };
    match op {
        "multiply" => multiply(cb, cs),
        "screen" => screen(cb, cs),
        "overlay" => hard_light(cs, cb),
        "darken" => cb.min(cs),
        "lighten" => cb.max(cs),
        "color-dodge" if cb == 0. => 0.,
        "color-dodge" if cs == 1. => 1.,
        "color-dodge" => (cb / (1. - cs)).min(1.),
        "color-burn" if cb == 1. => 1.,
        "color-burn" if cs == 0. => 0.,
        "color-burn" => 1. - ((1. - cb) / cs).min(1.),
        "hard-light" => hard_light(cb, cs),
        "soft-light" => match cs <= 0.5 {
            true => cb - (1. - 2. * cs) * cb * (1. - cb),
            false => {
                let d = match cb <= 0.25 {
                    true => ((16. * cb - 12.) * cb + 4.) * cb,
                    false => cb.sqrt(),
                };
                cb + (2. * cs - 1.) * (d - cb)
            }
        },
        "difference" => (cb - cs).abs(),
        "exclusion" => cb + cs - 2. * cb * cs,
        other => panic!("{other} is not separable"),
    }
}

type Rgb = [f64; 3];
fn lum(c: Rgb) -> f64 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}
fn clip_color(c: Rgb) -> Rgb {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut c = c;
    if n < 0. {
        c = c.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1. {
        c = c.map(|v| l + (v - l) * (1. - l) / (x - l));
    }
    c
}
fn set_lum(c: Rgb, l: f64) -> Rgb {
    let d = l - lum(c);
    clip_color(c.map(|v| v + d))
}
fn sat(c: Rgb) -> f64 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}
/// `SetSat`: the maximum channel to `s`, the minimum to 0 and the middle in
/// proportion; an achromatic colour to 0.
fn set_sat(c: Rgb, s: f64) -> Rgb {
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    match x > n {
        true => c.map(|v| (v - n) * s / (x - n)),
        false => [0.; 3],
    }
}
/// The specification's `B(Cb, Cs)` for any of the fourteen.
pub fn blend(op: &str, cb: Rgb, cs: Rgb) -> Rgb {
    match op {
        "hue" => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        "saturation" => set_lum(set_sat(cb, sat(cs)), lum(cb)),
        "color" => set_lum(cs, lum(cb)),
        "luminosity" => set_lum(cb, lum(cs)),
        _ => std::array::from_fn(|i| separable(op, cb[i], cs[i])),
    }
}

/// The fourteen, in the painter's order.
pub const OPERATORS: [&str; 14] = [
    "multiply",
    "overlay",
    "darken",
    "lighten",
    "color-dodge",
    "color-burn",
    "hard-light",
    "soft-light",
    "difference",
    "exclusion",
    "hue",
    "saturation",
    "color",
    "luminosity",
];

/// The premultiplied result, 0 to 1, of source colour `cs` at alpha `a_s`
/// composited by `op` over the backdrop `cb` at alpha `a_b` with
/// source-over's Porter-Duff terms, then interpolated from the backdrop by
/// `coverage`, as a rasteriser applies a partly covered pixel.
pub fn composite(op: &str, cs: Rgb, a_s: f64, cb: Rgb, a_b: f64, coverage: f64) -> [f64; 4] {
    let b = blend(op, cb, cs);
    let full: [f64; 4] = std::array::from_fn(|i| match i {
        3 => a_s + a_b * (1. - a_s),
        _ => a_s * (1. - a_b) * cs[i] + a_s * a_b * b[i] + (1. - a_s) * a_b * cb[i],
    });
    let backdrop = [cb[0] * a_b, cb[1] * a_b, cb[2] * a_b, a_b];
    std::array::from_fn(|i| backdrop[i] + (full[i] - backdrop[i]) * coverage)
}

/// The premultiplied backdrop byte `d` unpremultiplied: colour and alpha in 0 to 1.
pub fn unpremultiply(d: [u8; 4]) -> (Rgb, f64) {
    let a = f64::from(d[3]);
    let c = match d[3] {
        0 => [0.; 3],
        _ => [0, 1, 2].map(|i| f64::from(d[i]) / a),
    };
    (c, a / 255.)
}

/// The byte an 8-bit store keeps for `v`.
pub fn stored(v: [f64; 4]) -> [u8; 4] {
    v.map(|c| (c.clamp(0., 1.) * 255.).round() as u8)
}

#[test]
fn the_reference_takes_the_specification_branches() {
    // A red-hued near grey over opaque red keeps red's hue: the source's
    // hue, red's saturation and luminance.
    let red = [1., 0., 0.];
    let hue = blend("hue", red, [103. / 255., 102. / 255., 102. / 255.]);
    assert!(
        (hue[0] - 1.).abs() < 1e-12 && hue[1].abs() < 1e-12,
        "{hue:?}"
    );
    // An achromatic source takes the backdrop's luminance with no saturation.
    let grey = blend("hue", red, [0.5; 3]);
    assert!(grey.iter().all(|v| (v - 0.3).abs() < 1e-12), "{grey:?}");
    // Each separable mode at its branch points.
    assert_eq!(separable("color-dodge", 0., 1.), 0.);
    assert_eq!(separable("color-dodge", 0.5, 1.), 1.);
    assert_eq!(separable("color-burn", 1., 0.), 1.);
    assert_eq!(separable("color-burn", 0.5, 0.), 0.);
    assert_eq!(separable("hard-light", 0.5, 0.5), 0.5 * 1.);
    assert_eq!(separable("overlay", 0.25, 1.), 0.5);
    assert!((separable("soft-light", 0.25, 1.) - 0.5).abs() < 1e-12);
    // Source-over's terms: an opaque source over anything is B where the
    // backdrop is opaque, and the source where it is transparent.
    let [r, g, b, a] = composite("multiply", [0.5; 3], 1., [0.5; 3], 0., 1.);
    assert_eq!([r, g, b, a], [0.5, 0.5, 0.5, 1.]);
}
