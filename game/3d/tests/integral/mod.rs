//! The shader's lobe written again in Rust, and its integrals over the
//! hemisphere. `direct` is `lit_direct` in `lit.wgsl`, and `pair` is `lit_env`;
//! a check on the device holds each equal to the shader (`lobe.rs`,
//! `glossy.rs`), so the integrals are of the shader's own lobe.
#![allow(dead_code)]

use std::f64::consts::PI;

pub fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// What a dielectric (F0 0.04) reflects of light at a cosine `x` to its normal.
pub fn dielectric(x: f64) -> f64 {
    0.04 + 0.96 * (1.0 - x).powi(5)
}

/// The shader's direct term for unit light: what a surface of a grey `base`
/// returns toward `v` of light arriving from `l`, times the cosine, for a
/// normal along +y.
pub fn direct(l: [f64; 3], v: [f64; 3], base: f64, metallic: f64, rough: f64) -> f64 {
    let (specular, diffuse) = terms(l, v, base, metallic, rough);
    specular + diffuse
}

/// The direct term's specular and diffuse parts. Diffuse light is what the
/// surface lets in, on the way in and on the way out.
pub fn terms(l: [f64; 3], v: [f64; 3], base: f64, metallic: f64, rough: f64) -> (f64, f64) {
    let nl = l[1];
    if nl <= 0.0 {
        return (0.0, 0.0);
    }
    let h = [l[0] + v[0], l[1] + v[1], l[2] + v[2]];
    let length = dot(h, h).sqrt();
    let h = h.map(|c| c / length);
    let (nv, nh) = (v[1].max(0.0001), h[1].max(0.0));
    let k = 1.0 - dot(v, h).max(0.0);
    let alpha = rough.clamp(0.045, 1.0).powi(2);
    let a2 = alpha * alpha;
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    let distribution = a2 / (PI * dd * dd);
    let visible =
        0.5 / (nl * (nv * nv * (1.0 - a2) + a2).sqrt() + nv * (nl * nl * (1.0 - a2) + a2).sqrt());
    let f0 = 0.04 + (base - 0.04) * metallic;
    let fresnel = f0 + (1.0 - f0) * k.powi(5);
    let diffuse = (1.0 - metallic) * (1.0 - dielectric(nl)) * (1.0 - dielectric(nv)) * base / PI;
    (distribution * visible * fresnel * nl, diffuse * nl)
}

/// The i-th of `n` points of the Hammersley set.
pub fn hammersley(i: u32, n: u32) -> (f64, f64) {
    (i as f64 / n as f64, i.reverse_bits() as f64 / 2f64.powi(32))
}

/// The view at `nv` to a normal along +y.
pub fn view(nv: f64) -> [f64; 3] {
    [(1.0 - nv * nv).sqrt(), nv, 0.0]
}

/// The direction of the GGX distribution of roughness `rough` at the point
/// `(u, w)` of the unit square: a half vector, as (x, cosine, z).
fn half(u: f64, w: f64, rough: f64) -> [f64; 3] {
    let alpha = rough.clamp(0.045, 1.0).powi(2);
    let phi = 2.0 * PI * w;
    let cos = ((1.0 - u) / (1.0 + (alpha * alpha - 1.0) * u)).sqrt();
    let sin = (1.0 - cos * cos).sqrt();
    [sin * phi.cos(), cos, sin * phi.sin()]
}

/// The distribution's density of a half vector whose cosine to the normal is
/// `nh`, per solid angle of the half vector.
fn distribution(nh: f64, rough: f64) -> f64 {
    let alpha = rough.clamp(0.045, 1.0).powi(2);
    let a2 = alpha * alpha;
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    a2 / (PI * dd * dd) * nh
}

/// `v` reflected about `h`.
fn reflect(v: [f64; 3], h: [f64; 3]) -> [f64; 3] {
    let vh = dot(v, h);
    [
        2.0 * vh * h[0] - v[0],
        2.0 * vh * h[1] - v[1],
        2.0 * vh * h[2] - v[2],
    ]
}

/// The integral over the hemisphere of the specular lobe times the cosine, as
/// its split-sum terms at `samples` points: `A` multiplies F0 and `B` is added
/// (the lobe with F0 one, a white metal's, is `A + B`).
pub fn split(rough: f64, nv: f64, samples: u32) -> (f64, f64) {
    let lobe = |l, v| direct(l, v, 1.0, 1.0, rough);
    integrate(&lobe, &|vh| (1.0 - vh).powi(5), rough, nv, samples)
}

/// What `lobe` returns of unit light over the hemisphere toward a view at
/// `nv`, at `samples` points.
pub fn albedo(lobe: &dyn Fn([f64; 3], [f64; 3]) -> f64, rough: f64, nv: f64, samples: u32) -> f64 {
    let (a, b) = integrate(lobe, &|_| 0.0, rough, nv, samples);
    a + b
}

/// The integral of `lobe` over the hemisphere toward a view at `nv`, split by
/// `share` of the cosine of each light's half vector to the view into the rest
/// and the share. A third of the `samples` points are drawn by the cosine, a
/// third by the distribution of roughness `rough` and a third evenly over the
/// hemisphere, each the same set, weighed by the balance of the three
/// densities: so a lobe the horizon cuts converges, and so does a rough one
/// seen at grazing, which does not vanish at the horizon where the other two
/// densities do.
fn integrate(
    lobe: &dyn Fn([f64; 3], [f64; 3]) -> f64,
    share: &dyn Fn(f64) -> f64,
    rough: f64,
    nv: f64,
    samples: u32,
) -> (f64, f64) {
    let v = view(nv);
    let (mut rest, mut part) = (0.0, 0.0);
    let each = samples / 3;
    for i in 0..3 * each {
        let (u, w) = hammersley(i / 3, each);
        let phi = 2.0 * PI * w;
        let l = match i % 3 {
            0 => {
                let sin = u.sqrt();
                [sin * phi.cos(), (1.0 - u).sqrt(), sin * phi.sin()]
            }
            1 => reflect(v, half(u, w, rough)),
            _ => {
                let sin = (1.0 - u * u).sqrt();
                [sin * phi.cos(), u, sin * phi.sin()]
            }
        };
        if l[1] <= 0.0 {
            continue;
        }
        let h = [l[0] + v[0], l[1] + v[1], l[2] + v[2]];
        let length = dot(h, h).sqrt();
        let h = h.map(|c| c / length);
        let vh = dot(v, h).max(1e-9);
        let cosine = l[1] / PI;
        let even = 0.5 / PI;
        let density = (cosine + distribution(h[1], rough) / (4.0 * vh) + even) / 3.0;
        let value = lobe(l, v) / density;
        rest += value * (1.0 - share(vh));
        part += value * share(vh);
    }
    let n = (3 * each) as f64;
    (rest / n, part / n)
}

/// The glossy pair the shader uses for the sky (`lit_env`): with
/// `t = n·v / (n·v + r²)`, the lobe's whole `E` is `Σ E[i][j] r^i t^j`, the
/// part added `B` is `(1 - n·v)^5 Σ B[i][j] r^i t^j`, and `A` is `E - B`; `E`
/// is held between zero and one and `B` between zero and `E`, so neither term
/// is negative and no material reflects more than it receives. `glossy.rs`
/// fits the coefficients to `split`.
pub fn pair(rough: f64, nv: f64) -> (f64, f64) {
    let rough = rough.clamp(0.045, 1.0);
    let nv = nv.max(0.0001);
    let t = nv / (nv + rough * rough);
    let poly = |c: &[[f64; 4]; 4]| {
        let mut sum = 0.0;
        for (i, row) in c.iter().enumerate() {
            for (j, c) in row.iter().enumerate() {
                sum += c * rough.powi(i as i32) * t.powi(j as i32);
            }
        }
        sum
    };
    let e = poly(&GLOSSY_E).clamp(0.0, 1.0);
    let b = ((1.0 - nv).powi(5) * poly(&GLOSSY_B)).clamp(0.0, e);
    (e - b, b)
}

/// The coefficients, as `glossy.rs`'s fit prints them; row `i` is `r^i`.
pub const GLOSSY_E: [[f64; 4]; 4] = [
    [1.01113, -0.63757, 1.07564, -0.41998],
    [-0.05792, 3.07180, -7.99081, 4.57494],
    [0.05971, -5.74946, 13.19774, -4.48335],
    [-0.01792, 0.67214, -2.37705, -2.54397],
];
pub const GLOSSY_B: [[f64; 4]; 4] = [
    [1.10273, -0.58102, 0.50836, -0.02915],
    [-3.00517, 4.84396, -3.63988, 2.77407],
    [2.79416, -9.30897, 3.88739, -1.70233],
    [-0.83250, 5.02069, 0.19293, 0.31068],
];
