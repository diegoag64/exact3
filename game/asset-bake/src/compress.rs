//! Host-only deterministic v2 block encoders (`ASTC 4×4`, `ASTC 8×8`, `BC7` Mode 6)
//! and bounded fail-closed KTX2 ingestion (LLP 1232.006 D1).
//!
//! Pure integer arithmetic only — zero floats, zero `unsafe`, zero external C
//! libraries, and zero runtime bytes (`exact-game-asset-bake` is never linked by
//! any game).

use crate::Fault;
use exact_game_asset::model_picture::{self, Encoding, CLASSES};

/// Monotonic encoder version hashed into the bake memo key so any encoder change
/// invalidates stale cached records deterministically.
pub const ENCODER_VERSION: u32 = 1;

/// ASTC 2D LDR block mode for a 4×4 weight grid with 2-bit weights (`0..=3`),
/// single weight plane (`D = 0`, `H = 0`, `B = 00`, `A = 10`, `R = 4`, row 1).
const ASTC_MODE_4X4_2BIT: u128 = 0x042;
/// ASTC Color Endpoint Mode 12: LDR RGBA Direct (8 × 8-bit endpoints).
const ASTC_CEM_RGBA_DIRECT: u128 = 12;
/// Unquantized 6-bit ASTC weights (`0..=64`) for 2-bit encoded weights (`0..=3`).
const ASTC_W2: [i64; 4] = [0, 21, 43, 64];

/// BC7 4-bit interpolation weights (`0..=64`) for indices `0..=15`.
const BC7_W4: [i64; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

/// KTX2 12-byte file identifier (`«KTX 20»\r\n\x1A\n`).
pub const KTX2_MAGIC: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];

const VK_FORMAT_BC7_UNORM_BLOCK: u32 = 145;
const VK_FORMAT_BC7_SRGB_BLOCK: u32 = 146;
const VK_FORMAT_ASTC_4X4_UNORM_BLOCK: u32 = 157;
const VK_FORMAT_ASTC_4X4_SRGB_BLOCK: u32 = 158;
const VK_FORMAT_ASTC_8X8_UNORM_BLOCK: u32 = 171;
const VK_FORMAT_ASTC_8X8_SRGB_BLOCK: u32 = 172;

/// Encodes a complete RGBA8 mip chain (`size` down to `1×1`) into a validated
/// `EXAR` v1 (RGBA8) or v2 (ASTC 4×4, ASTC 8×8, BC7) model-picture record.
pub fn encode_chain(
    rgba_chain: &[u8],
    size: u32,
    srgb: bool,
    encoding: Encoding,
) -> Result<Vec<u8>, Fault> {
    let fault = |why: &str| {
        Fault::new(
            "A-model-picture",
            why.into(),
            "export a PNG of at most 1024 pixels on either side",
        )
    };
    if !CLASSES.contains(&size) {
        return Err(fault("picture size is not a valid model picture class"));
    }
    if rgba_chain.len() != Encoding::Rgba8.chain_bytes(size) {
        return Err(fault("invalid RGBA mip chain length"));
    }
    if encoding == Encoding::Rgba8 {
        return model_picture::write_encoded(size, srgb, Encoding::Rgba8, rgba_chain)
            .map_err(|_| fault("invalid mip chain"));
    }

    let mut encoded = Vec::with_capacity(encoding.chain_bytes(size));
    let mut offset = 0usize;
    let mut side = size;
    while side > 0 {
        let level_rgba_len = Encoding::Rgba8.level_bytes(side);
        let level = &rgba_chain[offset..offset + level_rgba_len];
        encode_level(level, side, encoding, &mut encoded);
        offset += level_rgba_len;
        side >>= 1;
    }
    model_picture::write_encoded(size, srgb, encoding, &encoded)
        .map_err(|_| fault("invalid encoded mip chain"))
}

fn encode_level(rgba: &[u8], side: u32, encoding: Encoding, out: &mut Vec<u8>) {
    let bs = encoding.block_size();
    let blocks = side.div_ceil(bs);
    for by in 0..blocks {
        let y0 = by * bs;
        let valid_h = (side - y0).min(bs) as usize;
        for bx in 0..blocks {
            let x0 = bx * bs;
            let valid_w = (side - x0).min(bs) as usize;
            let block = match encoding {
                Encoding::Astc4x4 => {
                    let texels = extract_4x4(rgba, side, x0, y0);
                    encode_astc_4x4(&texels, valid_w, valid_h)
                }
                Encoding::Astc8x8 => {
                    let texels = extract_8x8(rgba, side, x0, y0);
                    encode_astc_8x8(&texels, valid_w, valid_h)
                }
                Encoding::Bc7 => {
                    let texels = extract_4x4(rgba, side, x0, y0);
                    encode_bc7_mode6(&texels, valid_w, valid_h)
                }
                Encoding::Rgba8 => unreachable!("handled before encode_level"),
            };
            out.extend_from_slice(&block);
        }
    }
}

fn extract_4x4(rgba: &[u8], side: u32, x0: u32, y0: u32) -> [[u8; 4]; 16] {
    let mut out = [[0u8; 4]; 16];
    for ly in 0..4u32 {
        let py = (y0 + ly).min(side - 1);
        for lx in 0..4u32 {
            let px = (x0 + lx).min(side - 1);
            let at = ((py * side + px) * 4) as usize;
            out[(ly * 4 + lx) as usize] = [rgba[at], rgba[at + 1], rgba[at + 2], rgba[at + 3]];
        }
    }
    out
}

fn extract_8x8(rgba: &[u8], side: u32, x0: u32, y0: u32) -> [[u8; 4]; 64] {
    let mut out = [[0u8; 4]; 64];
    for ly in 0..8u32 {
        let py = (y0 + ly).min(side - 1);
        for lx in 0..8u32 {
            let px = (x0 + lx).min(side - 1);
            let at = ((py * side + px) * 4) as usize;
            out[(ly * 8 + lx) as usize] = [rgba[at], rgba[at + 1], rgba[at + 2], rgba[at + 3]];
        }
    }
    out
}

/// Checks whether all valid texels `(x < valid_w && y < valid_h)` share one colour.
fn uniform_colour(
    texels: &[[u8; 4]],
    stride: usize,
    valid_w: usize,
    valid_h: usize,
) -> Option<[u8; 4]> {
    let first = texels[0];
    for y in 0..valid_h {
        for x in 0..valid_w {
            if texels[y * stride + x] != first {
                return None;
            }
        }
    }
    Some(first)
}

/// Canonical 2D LDR void-extent block (no extent coordinates: all-1s in bits 12..64).
/// Matches `white_block` in `game/3d/src/models.rs` byte-for-byte on solid opaque white.
pub fn astc_void_extent(c: [u8; 4]) -> [u8; 16] {
    [
        0xFC, 0xFD, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, c[0], c[0], c[1], c[1], c[2], c[2], c[3],
        c[3],
    ]
}

/// Pure-integer principal RGBA axis endpoints via 4×4 integer covariance + power iteration.
fn principal_endpoints(
    texels: &[[u8; 4]],
    stride: usize,
    valid_w: usize,
    valid_h: usize,
) -> ([u8; 4], [u8; 4]) {
    let count = (valid_w * valid_h) as i64;
    let mut sum = [0i64; 4];
    for y in 0..valid_h {
        for x in 0..valid_w {
            let p = texels[y * stride + x];
            for c in 0..4 {
                sum[c] += i64::from(p[c]);
            }
        }
    }
    let mut cov = [[0i64; 4]; 4];
    let mut best_dist = -1i64;
    let mut axis = [1i64, 1, 1, 0];
    for y in 0..valid_h {
        for x in 0..valid_w {
            let p = texels[y * stride + x];
            let d = [
                i64::from(p[0]) * count - sum[0],
                i64::from(p[1]) * count - sum[1],
                i64::from(p[2]) * count - sum[2],
                i64::from(p[3]) * count - sum[3],
            ];
            let dist = d[0] * d[0] + d[1] * d[1] + d[2] * d[2] + d[3] * d[3];
            if dist > best_dist {
                best_dist = dist;
                axis = d;
            }
            for a in 0..4 {
                for b in 0..4 {
                    cov[a][b] += d[a] * d[b];
                }
            }
        }
    }
    axis = rescale_axis(axis);
    for _ in 0..6 {
        let mut next = [0i64; 4];
        for a in 0..4 {
            let mut acc = 0i128;
            for b in 0..4 {
                acc += i128::from(cov[a][b]) * i128::from(axis[b]);
            }
            next[a] = rescale_i128(acc);
        }
        let next = rescale_axis(next);
        if next == [0; 4] {
            break;
        }
        axis = next;
    }

    let mut min_proj = i64::MAX;
    let mut max_proj = i64::MIN;
    let mut e0 = texels[0];
    let mut e1 = texels[0];
    for y in 0..valid_h {
        for x in 0..valid_w {
            let p = texels[y * stride + x];
            let proj = i64::from(p[0]) * axis[0]
                + i64::from(p[1]) * axis[1]
                + i64::from(p[2]) * axis[2]
                + i64::from(p[3]) * axis[3];
            if proj < min_proj {
                min_proj = proj;
                e0 = p;
            }
            if proj > max_proj {
                max_proj = proj;
                e1 = p;
            }
        }
    }
    (e0, e1)
}

fn rescale_i128(v: i128) -> i64 {
    let mag = v.unsigned_abs();
    if mag <= (1u128 << 40) {
        v as i64
    } else {
        let shift = (128 - mag.leading_zeros()) - 40;
        (v >> shift) as i64
    }
}

fn rescale_axis(v: [i64; 4]) -> [i64; 4] {
    let max_abs = v.iter().map(|x| x.unsigned_abs()).max().unwrap_or(0);
    if max_abs <= 1024 {
        return v;
    }
    let shift = (64 - max_abs.leading_zeros()).saturating_sub(10);
    v.map(|x| x >> shift)
}

#[inline]
fn interp64(e0: [u8; 4], e1: [u8; 4], w: i64) -> [i64; 4] {
    let iw = 64 - w;
    [
        (iw * i64::from(e0[0]) + w * i64::from(e1[0]) + 32) >> 6,
        (iw * i64::from(e0[1]) + w * i64::from(e1[1]) + 32) >> 6,
        (iw * i64::from(e0[2]) + w * i64::from(e1[2]) + 32) >> 6,
        (iw * i64::from(e0[3]) + w * i64::from(e1[3]) + 32) >> 6,
    ]
}

#[inline]
fn sq_err(p: [u8; 4], q: [i64; 4]) -> i64 {
    let dr = i64::from(p[0]) - q[0];
    let dg = i64::from(p[1]) - q[1];
    let db = i64::from(p[2]) - q[2];
    let da = i64::from(p[3]) - q[3];
    dr * dr + dg * dg + db * db + da * da
}

/// Solves 2×2 integer least-squares normal equations for `(e0, e1)` given per-texel
/// effective weights `eff_w` in `0..=64` over valid texels.
fn refine_endpoints(
    texels: &[[u8; 4]],
    eff_w: &[i64],
    stride: usize,
    valid_w: usize,
    valid_h: usize,
    fallback: ([u8; 4], [u8; 4]),
) -> ([u8; 4], [u8; 4]) {
    let mut a2 = 0i64;
    let mut b2 = 0i64;
    let mut ab = 0i64;
    let mut rhs0 = [0i64; 4];
    let mut rhs1 = [0i64; 4];
    for y in 0..valid_h {
        for x in 0..valid_w {
            let idx = y * stride + x;
            let b = eff_w[idx];
            let a = 64 - b;
            a2 += a * a;
            b2 += b * b;
            ab += a * b;
            let p = texels[idx];
            for c in 0..4 {
                let v = i64::from(p[c]);
                rhs0[c] += a * v;
                rhs1[c] += b * v;
            }
        }
    }
    let det = i128::from(a2) * i128::from(b2) - i128::from(ab) * i128::from(ab);
    if det <= 0 {
        return fallback;
    }
    let mut e0 = [0u8; 4];
    let mut e1 = [0u8; 4];
    for c in 0..4 {
        let n0 = (i128::from(b2) * i128::from(rhs0[c]) - i128::from(ab) * i128::from(rhs1[c])) * 64;
        let n1 = (i128::from(a2) * i128::from(rhs1[c]) - i128::from(ab) * i128::from(rhs0[c])) * 64;
        e0[c] = div_round_clamp_u8(n0, det);
        e1[c] = div_round_clamp_u8(n1, det);
    }
    (e0, e1)
}

fn div_round_clamp_u8(num: i128, den: i128) -> u8 {
    if num <= 0 {
        return 0;
    }
    let val = (num + den / 2) / den;
    val.clamp(0, 255) as u8
}

/// Encodes one 4×4 block into a spec-compliant 128-bit ASTC 4×4 LDR block.
pub fn encode_astc_4x4(texels: &[[u8; 4]; 16], valid_w: usize, valid_h: usize) -> [u8; 16] {
    if let Some(c) = uniform_colour(texels, 4, valid_w, valid_h) {
        return astc_void_extent(c);
    }
    let (mut e0, mut e1) = principal_endpoints(texels, 4, valid_w, valid_h);
    let (mut weights, mut err) = assign_astc_4x4_weights(texels, e0, e1, valid_w, valid_h);

    let eff_w: [i64; 16] = std::array::from_fn(|i| ASTC_W2[weights[i] as usize]);
    let (re0, re1) = refine_endpoints(texels, &eff_w, 4, valid_w, valid_h, (e0, e1));
    let (rweights, rerr) = assign_astc_4x4_weights(texels, re0, re1, valid_w, valid_h);
    if rerr < err {
        e0 = re0;
        e1 = re1;
        weights = rweights;
        err = rerr;
    }
    let _ = err;
    pack_astc_4x4_grid(e0, e1, weights)
}

fn assign_astc_4x4_weights(
    texels: &[[u8; 4]; 16],
    e0: [u8; 4],
    e1: [u8; 4],
    valid_w: usize,
    valid_h: usize,
) -> ([u8; 16], i64) {
    let palette = [
        interp64(e0, e1, ASTC_W2[0]),
        interp64(e0, e1, ASTC_W2[1]),
        interp64(e0, e1, ASTC_W2[2]),
        interp64(e0, e1, ASTC_W2[3]),
    ];
    let mut weights = [0u8; 16];
    let mut total_err = 0i64;
    for y in 0..4 {
        for x in 0..4 {
            let i = y * 4 + x;
            let mut best_q = 0u8;
            let mut best_e = i64::MAX;
            for (q, &cand) in palette.iter().enumerate() {
                let e = sq_err(texels[i], cand);
                if e < best_e {
                    best_e = e;
                    best_q = q as u8;
                }
            }
            weights[i] = best_q;
            if x < valid_w && y < valid_h {
                total_err += best_e;
            }
        }
    }
    (weights, total_err)
}

/// Precomputed Khronos ASTC 8×8 -> 4×4 bilinear infill entry for one texel `(s, t)`.
#[derive(Clone, Copy)]
struct InfillTap {
    idx: [u8; 4],
    w: [i64; 4],
}

/// Exact Khronos ASTC 8×8 weight-infill table for a 4×4 weight grid (`Ds = Dt = 146`).
const fn astc_8x8_infill_table() -> [InfillTap; 64] {
    let mut table = [InfillTap {
        idx: [0; 4],
        w: [0; 4],
    }; 64];
    let mut t = 0usize;
    while t < 8 {
        let gt = (146 * t * 3 + 32) >> 6;
        let jt = gt >> 4;
        let ft = (gt & 0xF) as i64;
        let jt1 = if jt < 3 { jt + 1 } else { 3 };
        let mut s = 0usize;
        while s < 8 {
            let gs = (146 * s * 3 + 32) >> 6;
            let js = gs >> 4;
            let fs = (gs & 0xF) as i64;
            let js1 = if js < 3 { js + 1 } else { 3 };
            let w11 = (fs * ft + 8) >> 4;
            let w10 = ft - w11;
            let w01 = fs - w11;
            let w00 = 16 - fs - ft + w11;
            table[t * 8 + s] = InfillTap {
                idx: [
                    (jt * 4 + js) as u8,
                    (jt * 4 + js1) as u8,
                    (jt1 * 4 + js) as u8,
                    (jt1 * 4 + js1) as u8,
                ],
                w: [w00, w01, w10, w11],
            };
            s += 1;
        }
        t += 1;
    }
    table
}

const ASTC_8X8_INFILL: [InfillTap; 64] = astc_8x8_infill_table();

#[inline]
fn infill_weight(grid: &[u8; 16], tap: &InfillTap) -> i64 {
    let sum = ASTC_W2[grid[tap.idx[0] as usize] as usize] * tap.w[0]
        + ASTC_W2[grid[tap.idx[1] as usize] as usize] * tap.w[1]
        + ASTC_W2[grid[tap.idx[2] as usize] as usize] * tap.w[2]
        + ASTC_W2[grid[tap.idx[3] as usize] as usize] * tap.w[3];
    (sum + 8) >> 4
}

fn eval_astc_8x8_error(
    texels: &[[u8; 4]; 64],
    e0: [u8; 4],
    e1: [u8; 4],
    grid: &[u8; 16],
    valid_w: usize,
    valid_h: usize,
) -> i64 {
    let mut err = 0i64;
    for y in 0..valid_h {
        for x in 0..valid_w {
            let i = y * 8 + x;
            let w = infill_weight(grid, &ASTC_8X8_INFILL[i]);
            err += sq_err(texels[i], interp64(e0, e1, w));
        }
    }
    err
}

/// Encodes one 8×8 block into a spec-compliant 128-bit ASTC 8×8 LDR block
/// using a decimated 4×4 2-bit weight grid (32 weight bits <= 96-bit cap).
pub fn encode_astc_8x8(texels: &[[u8; 4]; 64], valid_w: usize, valid_h: usize) -> [u8; 16] {
    if let Some(c) = uniform_colour(texels, 8, valid_w, valid_h) {
        return astc_void_extent(c);
    }
    let (mut e0, mut e1) = principal_endpoints(texels, 8, valid_w, valid_h);
    // Keep RGB sum ordered before weight optimization so blue-contraction never triggers.
    if rgb_sum(e1) < rgb_sum(e0) {
        std::mem::swap(&mut e0, &mut e1);
    }

    // Project each texel onto `(e0, e1)` to estimate ideal continuous weights (`0..=64`),
    // then pool onto the 4×4 weight grid weighted by the exact Khronos bilinear infill taps.
    let mut num = [0i64; 16];
    let mut den = [0i64; 16];
    let dir = [
        i64::from(e1[0]) - i64::from(e0[0]),
        i64::from(e1[1]) - i64::from(e0[1]),
        i64::from(e1[2]) - i64::from(e0[2]),
        i64::from(e1[3]) - i64::from(e0[3]),
    ];
    let dir_len2 = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2] + dir[3] * dir[3];
    for y in 0..valid_h {
        for x in 0..valid_w {
            let i = y * 8 + x;
            let p = texels[i];
            let ideal_w = if dir_len2 > 0 {
                let dot = (i64::from(p[0]) - i64::from(e0[0])) * dir[0]
                    + (i64::from(p[1]) - i64::from(e0[1])) * dir[1]
                    + (i64::from(p[2]) - i64::from(e0[2])) * dir[2]
                    + (i64::from(p[3]) - i64::from(e0[3])) * dir[3];
                ((dot * 64 + dir_len2 / 2) / dir_len2).clamp(0, 64)
            } else {
                0
            };
            let tap = &ASTC_8X8_INFILL[i];
            for k in 0..4 {
                if tap.w[k] > 0 {
                    let g = tap.idx[k] as usize;
                    num[g] += ideal_w * tap.w[k];
                    den[g] += tap.w[k];
                }
            }
        }
    }
    let mut grid = [0u8; 16];
    for g in 0..16 {
        let w = if den[g] > 0 {
            (num[g] + den[g] / 2) / den[g]
        } else {
            0
        };
        grid[g] = nearest_astc_w2(w);
    }

    // One least-squares endpoint refinement using the exact infilled weights.
    let eff_w: [i64; 64] = std::array::from_fn(|i| infill_weight(&grid, &ASTC_8X8_INFILL[i]));
    let cur_err = eval_astc_8x8_error(texels, e0, e1, &grid, valid_w, valid_h);
    let (mut re0, mut re1) = refine_endpoints(texels, &eff_w, 8, valid_w, valid_h, (e0, e1));
    let mut rgrid = grid;
    if rgb_sum(re1) < rgb_sum(re0) {
        std::mem::swap(&mut re0, &mut re1);
        for q in &mut rgrid {
            *q = 3 - *q;
        }
    }
    if eval_astc_8x8_error(texels, re0, re1, &rgrid, valid_w, valid_h) < cur_err {
        e0 = re0;
        e1 = re1;
        grid = rgrid;
    }

    // Two coordinate-descent passes over the 16 grid nodes optimizing against exact infill.
    for _ in 0..2 {
        let mut improved = false;
        for node in 0..16u8 {
            let orig = grid[node as usize];
            let mut best_q = orig;
            let mut best_err = i64::MAX;
            for cand in 0..4u8 {
                grid[node as usize] = cand;
                let mut err = 0i64;
                for y in 0..valid_h {
                    for x in 0..valid_w {
                        let i = y * 8 + x;
                        let tap = &ASTC_8X8_INFILL[i];
                        if (tap.idx[0] == node && tap.w[0] > 0)
                            || (tap.idx[1] == node && tap.w[1] > 0)
                            || (tap.idx[2] == node && tap.w[2] > 0)
                            || (tap.idx[3] == node && tap.w[3] > 0)
                        {
                            let w = infill_weight(&grid, tap);
                            err += sq_err(texels[i], interp64(e0, e1, w));
                        }
                    }
                }
                if err < best_err {
                    best_err = err;
                    best_q = cand;
                }
            }
            grid[node as usize] = best_q;
            if best_q != orig {
                improved = true;
            }
        }
        if !improved {
            break;
        }
    }

    pack_astc_4x4_grid(e0, e1, grid)
}

#[inline]
fn rgb_sum(c: [u8; 4]) -> u16 {
    u16::from(c[0]) + u16::from(c[1]) + u16::from(c[2])
}

#[inline]
fn nearest_astc_w2(w: i64) -> u8 {
    let mut best_q = 0u8;
    let mut best_d = i64::MAX;
    for (q, &val) in ASTC_W2.iter().enumerate() {
        let d = (w - val).abs();
        if d < best_d {
            best_d = d;
            best_q = q as u8;
        }
    }
    best_q
}

/// Packs 1-partition CEM 12 (LDR RGBA Direct) + 4×4 2-bit weight grid into 128 bits.
/// Enforces `R1 + G1 + B1 >= R0 + G0 + B0` so ASTC blue-contraction is never triggered.
fn pack_astc_4x4_grid(mut e0: [u8; 4], mut e1: [u8; 4], mut weights: [u8; 16]) -> [u8; 16] {
    if rgb_sum(e1) < rgb_sum(e0) {
        std::mem::swap(&mut e0, &mut e1);
        for q in &mut weights {
            *q = 3 - *q;
        }
    }
    let mut bits: u128 = ASTC_MODE_4X4_2BIT | (ASTC_CEM_RGBA_DIRECT << 13);
    let endpoints = [e0[0], e1[0], e0[1], e1[1], e0[2], e1[2], e0[3], e1[3]];
    for (k, &v) in endpoints.iter().enumerate() {
        bits |= u128::from(v) << (17 + k * 8);
    }
    let mut wstream = 0u128;
    for (i, &q) in weights.iter().enumerate() {
        wstream |= u128::from(q & 3) << (i * 2);
    }
    bits |= wstream.reverse_bits();
    bits.to_le_bytes()
}

/// Nearest 7-bit endpoint value for BC7 Mode 6 given shared P-bit `p` (`0` or `1`).
#[inline]
fn quantize_bc7_7(v: u8, p: u8) -> u8 {
    if p == 0 {
        ((u16::from(v) + 1) >> 1).min(127) as u8
    } else {
        (v >> 1).min(127)
    }
}

/// Encodes one 4×4 block into a spec-compliant 128-bit BC7 Mode 6 block.
/// Matches `white_block` in `game/3d/src/models.rs` byte-for-byte on solid opaque white.
pub fn encode_bc7_mode6(texels: &[[u8; 4]; 16], valid_w: usize, valid_h: usize) -> [u8; 16] {
    let (mut e0, mut e1) = if let Some(c) = uniform_colour(texels, 4, valid_w, valid_h) {
        (c, c)
    } else {
        let (e0, e1) = principal_endpoints(texels, 4, valid_w, valid_h);
        let (idx, err) = assign_bc7_indices(texels, e0, e1, valid_w, valid_h);
        let eff_w: [i64; 16] = std::array::from_fn(|i| BC7_W4[idx[i] as usize]);
        let (re0, re1) = refine_endpoints(texels, &eff_w, 4, valid_w, valid_h, (e0, e1));
        let (_, rerr) = assign_bc7_indices(texels, re0, re1, valid_w, valid_h);
        if rerr < err {
            (re0, re1)
        } else {
            (e0, e1)
        }
    };

    // Evaluate all 4 `(P0, P1)` pairs for the 7+1-bit endpoints, checking equal-P pairs
    // first so uniform all-even / all-odd blocks (including solid white) emit canonical
    // `P0 == P1` with zero indices (`white_block` byte-identical on `[255, 255, 255, 255]`).
    let mut best_err = i64::MAX;
    let mut best = ([0u8; 4], [0u8; 4], 0u8, 0u8, [0u8; 16]);
    for (p0, p1) in [(0u8, 0u8), (1, 1), (0, 1), (1, 0)] {
        let q0 = [
            quantize_bc7_7(e0[0], p0),
            quantize_bc7_7(e0[1], p0),
            quantize_bc7_7(e0[2], p0),
            quantize_bc7_7(e0[3], p0),
        ];
        let c0 = q0.map(|v| (v << 1) | p0);
        let q1 = [
            quantize_bc7_7(e1[0], p1),
            quantize_bc7_7(e1[1], p1),
            quantize_bc7_7(e1[2], p1),
            quantize_bc7_7(e1[3], p1),
        ];
        let c1 = q1.map(|v| (v << 1) | p1);
        let (indices, err) = assign_bc7_indices(texels, c0, c1, valid_w, valid_h);
        if err < best_err {
            best_err = err;
            best = (q0, q1, p0, p1, indices);
        }
    }
    let _ = (&mut e0, &mut e1);
    let (mut q0, mut q1, mut p0, mut p1, mut indices) = best;
    // Enforce BC7 Mode 6 anchor index MSB == 0 by swapping endpoints if needed.
    if indices[0] >= 8 {
        std::mem::swap(&mut q0, &mut q1);
        std::mem::swap(&mut p0, &mut p1);
        for idx in &mut indices {
            *idx = 15 - *idx;
        }
    }
    pack_bc7_mode6(q0, q1, p0, p1, indices)
}

fn assign_bc7_indices(
    texels: &[[u8; 4]; 16],
    e0: [u8; 4],
    e1: [u8; 4],
    valid_w: usize,
    valid_h: usize,
) -> ([u8; 16], i64) {
    let palette: [[i64; 4]; 16] = std::array::from_fn(|i| interp64(e0, e1, BC7_W4[i]));
    let mut indices = [0u8; 16];
    let mut total_err = 0i64;
    for y in 0..4 {
        for x in 0..4 {
            let i = y * 4 + x;
            let mut best_k = 0u8;
            let mut best_e = i64::MAX;
            for (k, &cand) in palette.iter().enumerate() {
                let e = sq_err(texels[i], cand);
                if e < best_e {
                    best_e = e;
                    best_k = k as u8;
                }
            }
            indices[i] = best_k;
            if x < valid_w && y < valid_h {
                total_err += best_e;
            }
        }
    }
    (indices, total_err)
}

fn pack_bc7_mode6(q0: [u8; 4], q1: [u8; 4], p0: u8, p1: u8, indices: [u8; 16]) -> [u8; 16] {
    debug_assert!(indices[0] < 8);
    // Bits 0..=6: Mode 6 = 0b100_0000 (bit 6 = 1).
    let mut bits: u128 = 1u128 << 6;
    // Bits 7..=62: R0, R1, G0, G1, B0, B1, A0, A1 (7 bits each).
    let eps = [q0[0], q1[0], q0[1], q1[1], q0[2], q1[2], q0[3], q1[3]];
    for (k, &v) in eps.iter().enumerate() {
        bits |= u128::from(v & 0x7F) << (7 + k * 7);
    }
    // Bits 63..=64: P0, P1.
    bits |= u128::from(p0 & 1) << 63;
    bits |= u128::from(p1 & 1) << 64;
    // Bits 65..=67: 3-bit anchor index for texel 0.
    bits |= u128::from(indices[0] & 0x7) << 65;
    // Bits 68..=127: 15 × 4-bit indices for texels 1..16.
    for (i, &idx) in indices.iter().enumerate().skip(1) {
        bits |= u128::from(idx & 0xF) << (68 + (i - 1) * 4);
    }
    bits.to_le_bytes()
}

/// Bounded fail-closed KTX2 ingestion (LLP 1232.006 D1, P13).
///
/// Accepts ONLY uncompressed (`supercompressionScheme == 0`), 2D non-array single-face
/// top-left-origin (`KTXorientation = "rd"` or absent) KTX2 files with complete mip
/// chains for `CLASSES = [256, 512, 1024]` and exact `VkFormat` matching `Astc4x4`,
/// `Astc8x8`, or `Bc7` with explicit sRGB/linear validation. Refuses everything else.
pub fn ingest_ktx2(bytes: &[u8], expected_srgb: bool) -> Result<(Encoding, Vec<u8>), Fault> {
    let fail = |why: &str| {
        Fault::new(
            "A-model-picture",
            format!("KTX2 refused: {why}"),
            "export uncompressed top-left KTX2 with complete ASTC 4x4, ASTC 8x8, or BC7 mips for 256/512/1024",
        )
    };
    if bytes.len() < 80 {
        return Err(fail("header shorter than 80 bytes"));
    }
    if bytes[..12] != KTX2_MAGIC {
        return Err(fail("bad KTX2 identifier"));
    }
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    let u64_at = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"));

    let vk_format = u32_at(12);
    let (encoding, vk_srgb) = match vk_format {
        VK_FORMAT_BC7_UNORM_BLOCK => (Encoding::Bc7, false),
        VK_FORMAT_BC7_SRGB_BLOCK => (Encoding::Bc7, true),
        VK_FORMAT_ASTC_4X4_UNORM_BLOCK => (Encoding::Astc4x4, false),
        VK_FORMAT_ASTC_4X4_SRGB_BLOCK => (Encoding::Astc4x4, true),
        VK_FORMAT_ASTC_8X8_UNORM_BLOCK => (Encoding::Astc8x8, false),
        VK_FORMAT_ASTC_8X8_SRGB_BLOCK => (Encoding::Astc8x8, true),
        _ => return Err(fail("unsupported VkFormat")),
    };
    if vk_srgb != expected_srgb {
        return Err(fail(
            "VkFormat sRGB/linear transfer does not match material slot",
        ));
    }
    if u32_at(16) != 1 {
        return Err(fail("typeSize must be 1 for block-compressed formats"));
    }
    let width = u32_at(20);
    let height = u32_at(24);
    let depth = u32_at(28);
    let layers = u32_at(32);
    let faces = u32_at(36);
    let levels = u32_at(40);
    let supercompression = u32_at(44);
    if !CLASSES.contains(&width) || width != height {
        return Err(fail("dimensions must be square 256, 512, or 1024"));
    }
    if depth != 0 || layers != 0 || faces != 1 {
        return Err(fail("must be a single-face non-array 2D texture"));
    }
    let expected_levels = u32::BITS - width.leading_zeros();
    if levels != expected_levels {
        return Err(fail("mip chain must be complete down to 1x1"));
    }
    if supercompression != 0 {
        return Err(fail("supercompressionScheme must be 0 (uncompressed)"));
    }
    let dfd_off = u32_at(48) as usize;
    let dfd_len = u32_at(52) as usize;
    let kvd_off = u32_at(56) as usize;
    let kvd_len = u32_at(60) as usize;
    let sgd_off = u64_at(64);
    let sgd_len = u64_at(72);
    if sgd_off != 0 || sgd_len != 0 {
        return Err(fail("supercompression global data must be empty"));
    }

    let level_index_end = 80usize
        .checked_add(
            (levels as usize)
                .checked_mul(24)
                .ok_or_else(|| fail("level index overflow"))?,
        )
        .ok_or_else(|| fail("level index overflow"))?;
    if bytes.len() < level_index_end {
        return Err(fail("truncated level index"));
    }

    // Validate optional DFD section bounds and basic-block transfer function when present.
    if dfd_len > 0 {
        let dfd_end = dfd_off
            .checked_add(dfd_len)
            .ok_or_else(|| fail("DFD offset overflow"))?;
        if dfd_off < level_index_end || dfd_end > bytes.len() || dfd_len < 4 {
            return Err(fail("invalid DFD section bounds"));
        }
        let total_size = u32_at(dfd_off) as usize;
        if total_size != dfd_len {
            return Err(fail("DFD totalSize mismatch"));
        }
        if dfd_len >= 28 {
            // Basic DFD block starts at offset 4: descriptorType bits 17..32 == 0,
            // transferFunction at byte 4 + 10 = byte 14 (1 = linear, 2 = sRGB).
            let vendor_type = u32_at(dfd_off + 4);
            if vendor_type == 0 {
                let transfer = bytes[dfd_off + 14];
                if transfer != 0 && (transfer == 2) != expected_srgb {
                    return Err(fail("DFD transferFunction disagrees with sRGB/linear"));
                }
            }
        }
    } else if dfd_off != 0 {
        return Err(fail("non-zero DFD offset with zero length"));
    }

    // Validate KVD section bounds and enforce top-left orientation (`KTXorientation == "rd"`).
    if kvd_len > 0 {
        let kvd_end = kvd_off
            .checked_add(kvd_len)
            .ok_or_else(|| fail("KVD offset overflow"))?;
        if kvd_off < level_index_end || kvd_end > bytes.len() {
            return Err(fail("invalid KVD section bounds"));
        }
        let mut cursor = kvd_off;
        while cursor < kvd_end {
            if kvd_end - cursor < 4 {
                return Err(fail("truncated KVD entry length"));
            }
            let kv_len = u32_at(cursor) as usize;
            cursor += 4;
            let entry_end = cursor
                .checked_add(kv_len)
                .ok_or_else(|| fail("KVD entry length overflow"))?;
            if entry_end > kvd_end {
                return Err(fail("KVD entry exceeds KVD section"));
            }
            let kv = &bytes[cursor..entry_end];
            let Some(nul) = kv.iter().position(|&b| b == 0) else {
                return Err(fail("KVD key missing NUL terminator"));
            };
            let key = &kv[..nul];
            let val = &kv[nul + 1..];
            if key == b"KTXorientation" {
                let trimmed = val.strip_suffix(b"\0").unwrap_or(val);
                if trimmed != b"rd" {
                    return Err(fail("KTXorientation must be top-left (`rd`)"));
                }
            }
            let padded = (kv_len + 3) & !3;
            cursor = cursor
                .checked_add(padded)
                .ok_or_else(|| fail("KVD padding overflow"))?;
            if cursor > kvd_end {
                return Err(fail("KVD padding exceeds KVD section"));
            }
        }
    } else if kvd_off != 0 {
        return Err(fail("non-zero KVD offset with zero length"));
    }

    // Validate and assemble all mip levels `0..levels` in order.
    let mut payload = Vec::with_capacity(encoding.chain_bytes(width));
    for l in 0..levels {
        let at = 80 + l as usize * 24;
        let off = u64_at(at);
        let len = u64_at(at + 8);
        let uncomp = u64_at(at + 16);
        let expected = encoding.level_bytes(width >> l) as u64;
        if len != expected || uncomp != expected {
            return Err(fail(
                "mip level byte length does not match expected block layout",
            ));
        }
        if off < level_index_end as u64 {
            return Err(fail("mip level overlaps header or level index"));
        }
        let end = off
            .checked_add(len)
            .ok_or_else(|| fail("mip level offset overflow"))?;
        if end > bytes.len() as u64 {
            return Err(fail("mip level extends past end of file"));
        }
        payload.extend_from_slice(&bytes[off as usize..end as usize]);
    }

    let record = model_picture::write_encoded(width, expected_srgb, encoding, &payload)
        .map_err(|_| fail("assembled mip chain failed EXAR validation"))?;
    Ok((encoding, record))
}
