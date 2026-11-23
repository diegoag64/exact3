//! Deterministic 64-bit sort key packing for 2D draw records:
//! `[unused: 13][blend: 2][layer: 16][mode: 1][order: 32]`.

use crate::{Blend, Order};
use std::ops::Range;

const BLEND_SHIFT: u32 = 49;
const LAYER_SHIFT: u32 = 33;
const MODE_SHIFT: u32 = 32;
const ORDER_SHIFT: u32 = 0;
const ORDER_BITS: u64 = 0xFFFF_FFFF;
const ORDER_MASK: u64 = ORDER_BITS << ORDER_SHIFT;

pub(crate) const OPAQUE_KEYS: Range<u64> = 0..(1u64 << BLEND_SHIFT);
pub(crate) const ALPHA_KEYS: Range<u64> = (1u64 << BLEND_SHIFT)..(2u64 << BLEND_SHIFT);

pub(crate) const ADD_KEYS: Range<u64> = (2u64 << BLEND_SHIFT)..(3u64 << BLEND_SHIFT);

pub(crate) fn encode_y(y: f32) -> u64 {
    if !y.is_finite() {
        crate::refusal::order_y(y);
    }
    let bits = if y == 0.0 { 0u32 } else { y.to_bits() };
    let asc = if (bits & 0x8000_0000) == 0 {
        bits ^ 0x8000_0000
    } else {
        !bits
    };
    !asc as u64
}

pub(crate) fn pack(blend: Blend, layer: i16, order: Order, world_y: f32) -> u64 {
    let band = blend as u64;
    let layer_bits = ((layer as u16) ^ 0x8000) as u64;
    let (mode, ord) = match order {
        Order::Y => (0u64, encode_y(world_y)),
        Order::Key(k) => (1u64, ((k as u32) ^ 0x8000_0000) as u64),
    };
    (band << BLEND_SHIFT)
        | (layer_bits << LAYER_SHIFT)
        | (mode << MODE_SHIFT)
        | (ord << ORDER_SHIFT)
}

pub(crate) fn rekey_y(sort: u64, world_y: f32) -> u64 {
    (sort & !ORDER_MASK) | (encode_y(world_y) << ORDER_SHIFT)
}

pub(crate) fn decode_order(sort: u64) -> Order {
    if ((sort >> MODE_SHIFT) & 1) == 0 {
        Order::Y
    } else {
        Order::Key((((sort >> ORDER_SHIFT) & ORDER_BITS) as u32 ^ 0x8000_0000) as i32)
    }
}
