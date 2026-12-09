//! Shared sprite payload encoding helpers (non-opt-in; linked by world sprites and screen HUD).

use crate::{refusal, Blend, Order};

pub(crate) const PAYLOAD: usize = 48;
pub(crate) const QUAD: [[f32; 2]; 6] = [
    [-0.5, -0.5],
    [0.5, -0.5],
    [0.5, 0.5],
    [-0.5, -0.5],
    [0.5, 0.5],
    [-0.5, 0.5],
];

/// The texture coordinates of a pixel rectangle of a picture of `size` pixels.
#[inline(always)]
pub(crate) fn uv([x, y, w, h]: [u32; 4], [aw, ah]: [u32; 2], flip: [bool; 2]) -> [f32; 4] {
    let (mut u0, mut u1) = (x as f32 / aw as f32, (x + w) as f32 / aw as f32);
    let (mut v0, mut v1) = (y as f32 / ah as f32, (y + h) as f32 / ah as f32);
    if flip[0] {
        std::mem::swap(&mut u0, &mut u1);
    }
    if flip[1] {
        std::mem::swap(&mut v0, &mut v1);
    }
    [u0, v0, u1, v1]
}

pub(crate) fn encode_payload(
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 2],
    aux: u32,
    extra: u32,
) -> [u8; PAYLOAD] {
    let words = [
        a[0].to_bits(),
        a[1].to_bits(),
        a[2].to_bits(),
        a[3].to_bits(),
        b[0].to_bits(),
        b[1].to_bits(),
        b[2].to_bits(),
        b[3].to_bits(),
        c[0].to_bits(),
        c[1].to_bits(),
        aux,
        extra,
    ];
    let mut out = [0u8; PAYLOAD];
    for i in 0..12 {
        out[i * 4..i * 4 + 4].copy_from_slice(&words[i].to_le_bytes());
    }
    out
}

pub(crate) fn pack_word1(kind: u32, blend: Blend, order: Order, glyph: u8, layer: i16) -> u32 {
    let blend_bits = blend as u32;
    let y_flag = u32::from(matches!(order, Order::Y)) << 6;
    (kind & 0xF)
        | (blend_bits << 4)
        | y_flag
        | ((glyph as u32) << 8)
        | ((layer as u16 as u32) << 16)
}

pub(crate) fn opaque_alpha(name: &'static str, blend: Blend, alpha: u8) {
    if blend == Blend::Opaque && alpha != 255 {
        refusal::alpha(name);
    }
}
