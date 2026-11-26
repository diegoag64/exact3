//! Colour pictures are resampled and filtered in linear light before storage.

use crate::{png, Fault, Seeds};
use exact_game_asset::model_picture::{self, CLASSES};
use exact_game_core::math;

/// Decodes a PNG once, refusing its dimensions before allocating its pixels.
pub fn bake(bytes: &[u8], srgb: bool, seeds: Seeds) -> Result<Vec<u8>, Fault> {
    let fault = |why| {
        Fault::new(
            "A-model-picture",
            why,
            "export a PNG of at most 1024 pixels on either side",
        )
    };
    let [width, height] = png::size(bytes, seeds).map_err(fault)?;
    let size = CLASSES
        .into_iter()
        .find(|n| width.max(height) <= *n)
        .ok_or_else(|| fault("picture exceeds the largest size class".into()))?;
    let img = png::decode(bytes, seeds).map_err(fault)?;
    let linear: [f32; 256] = std::array::from_fn(|i| {
        let s = i as f32 / 255.0;
        if !srgb {
            s
        } else if s <= 0.04045 {
            s / 12.92
        } else {
            math::powf((s + 0.055) / 1.055, 2.4)
        }
    });
    let mut level = resample(&img.rgba, [width, height], size, &linear);
    let mut all = level.clone();
    let mut side = size;
    while side > 1 {
        level = resample(&level, [side, side], side / 2, &linear);
        all.extend(&level);
        side /= 2;
    }
    model_picture::write(size, srgb, &all).map_err(|_| fault("invalid mip chain".into()))
}

fn resample(pixels: &[u8], source: [u32; 2], size: u32, linear: &[f32; 256]) -> Vec<u8> {
    let encode = |f: f32| {
        let i = linear.partition_point(|v| *v < f);
        if i == 0 {
            0
        } else if i >= 256 {
            255
        } else if f - linear[i - 1] < linear[i] - f {
            (i - 1) as u8
        } else {
            i as u8
        }
    };
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let xy = [x, y];
            let at: [f32; 2] = std::array::from_fn(|i| {
                (xy[i] as f32 + 0.5) * source[i] as f32 / size as f32 - 0.5
            });
            let base = at.map(|v| math::floor(v) as i32);
            let f: [f32; 2] = std::array::from_fn(|i| at[i] - base[i] as f32);
            let mut value = [0.0f32; 4];
            for j in 0..2 {
                for i in 0..2 {
                    let px = (base[0] + i).clamp(0, source[0] as i32 - 1) as u32;
                    let py = (base[1] + j).clamp(0, source[1] as i32 - 1) as u32;
                    let p = &pixels[((py * source[0] + px) * 4) as usize..][..4];
                    let weight = (if i == 0 { 1.0 - f[0] } else { f[0] })
                        * (if j == 0 { 1.0 - f[1] } else { f[1] });
                    for k in 0..4 {
                        value[k] += weight
                            * if k == 3 {
                                p[k] as f32 / 255.0
                            } else {
                                linear[p[k] as usize]
                            };
                    }
                }
            }
            out.extend(value[..3].iter().map(|v| encode(*v)));
            out.push((value[3] * 255.0 + 0.5) as u8);
        }
    }
    out
}
