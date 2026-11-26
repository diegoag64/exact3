//! A model picture's mip chain (LLP 1183.007 L7): `EXAR`, kind 6, version 1,
//! class (0, 1, 2), sRGB (0 or 1), eight zero bytes, then RGBA8 levels from
//! the class's square down to one pixel. Levels have no padding.

use crate::Refused;

pub const CLASSES: [u32; 3] = [256, 512, 1024];

/// A checked chain borrowing its levels, with no allocation on opening.
pub struct Mips<'a> {
    bytes: &'a [u8],
    pub size: u32,
    pub srgb: bool,
}

impl<'a> Mips<'a> {
    /// Refuses wrong headers, classes and lengths before exposing a level.
    pub fn read(bytes: &'a [u8]) -> Result<Self, Refused> {
        if bytes.len() < 16 {
            return Err(Refused::Short);
        }
        if &bytes[..4] != b"EXAR" {
            return Err(Refused::Magic);
        }
        if bytes[4] != 6 {
            return Err(Refused::Kind);
        }
        if bytes[5] != 1 {
            return Err(Refused::Version);
        }
        let size = *CLASSES.get(bytes[6] as usize).ok_or(Refused::Field)?;
        if bytes[7] > 1 || bytes[8..16] != [0; 8] {
            return Err(Refused::Field);
        }
        if bytes.len() != 16 + ((size * size * 4 - 1) / 3 * 4) as usize {
            return Err(Refused::Length);
        }
        Ok(Self {
            bytes,
            size,
            srgb: bytes[7] != 0,
        })
    }

    pub fn levels(&self) -> u32 {
        u32::BITS - self.size.leading_zeros()
    }

    /// The square side and tightly packed RGBA bytes of a mip, or none past it.
    pub fn level(&self, mip: u32) -> Option<(u32, &'a [u8])> {
        if mip >= self.levels() {
            return None;
        }
        let side = self.size >> mip;
        let at = 16 + ((self.size * self.size - side * side) / 3 * 4 * 4) as usize;
        Some((side, &self.bytes[at..at + (side * side * 4) as usize]))
    }
}

/// Writes the header once and validates the supplied concatenated mip levels.
pub fn write(size: u32, srgb: bool, levels: &[u8]) -> Result<Vec<u8>, Refused> {
    let class = CLASSES
        .iter()
        .position(|v| *v == size)
        .ok_or(Refused::Field)?;
    let expected = ((size * size * 4 - 1) / 3 * 4) as usize;
    if levels.len() != expected {
        return Err(Refused::Length);
    }
    let mut out = Vec::with_capacity(16 + expected);
    out.extend(b"EXAR");
    out.extend([6, 1, class as u8, u8::from(srgb)]);
    out.extend([0; 8]);
    out.extend(levels);
    Ok(out)
}
