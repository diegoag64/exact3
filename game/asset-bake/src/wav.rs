//! A WAV decoder: integer PCM at 8, 16, 24 and 32 bits and 32-bit float, one
//! channel or two, to sixteen bits. Every chunk's length is checked against the
//! file before its data is read.

/// A decoded sound: its rate, its channels, and its samples interleaved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    pub rate: u32,
    pub channels: u8,
    pub samples: Vec<i16>,
}

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// A sample of `bits` at `s`, to sixteen bits, rounded to nearest.
fn sixteen(s: &[u8], bits: u16, float: bool) -> i16 {
    let round = |v: i64, shift: u32| ((v + (1 << (shift - 1))) >> shift).clamp(-32_768, 32_767);
    let v = match (bits, float) {
        (8, _) => (i64::from(s[0]) - 128) << 8,
        (16, _) => i64::from(i16::from_le_bytes([s[0], s[1]])),
        (24, _) => round(i64::from(i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8), 8),
        (_, false) => round(i64::from(i32::from_le_bytes([s[0], s[1], s[2], s[3]])), 16),
        (_, true) => {
            let x = f32::from_le_bytes([s[0], s[1], s[2], s[3]]);
            let x = if x.is_nan() { 0.0 } else { x.clamp(-1.0, 1.0) };
            (x * 32_767.0).round() as i64
        }
    };
    v as i16
}

/// Decodes a WAV file, refusing with a sentence what it cannot read.
pub fn decode(bytes: &[u8]) -> Result<Sound, String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("is not a WAV file: it does not begin `RIFF` … `WAVE`".into());
    }
    let (mut at, mut format, mut data) = (12, None, None);
    while at + 8 <= bytes.len() {
        let (id, len) = (&bytes[at..at + 4], le32(bytes, at + 4) as usize);
        if bytes.len() - at - 8 < len {
            let name = String::from_utf8_lossy(id);
            return Err(format!(
                "has a chunk (`{name}`) whose length runs past the end of the file"
            ));
        }
        let body = &bytes[at + 8..at + 8 + len];
        match id {
            b"fmt " if len < 16 => return Err("has a format chunk shorter than 16 bytes".into()),
            b"fmt " => format = Some(body),
            b"data" => data = Some(body),
            _ => {}
        }
        at += 8 + len + len % 2;
    }
    let (Some(f), Some(data)) = (format, data) else {
        return Err("has no format chunk (`fmt `) or no data chunk (`data`)".into());
    };
    let (tag, channels, rate, align, bits) =
        (le16(f, 0), le16(f, 2), le32(f, 4), le16(f, 12), le16(f, 14));
    let tag = match (tag, f.len() >= 26) {
        (0xfffe, true) => le16(f, 24),
        (0xfffe, false) => {
            return Err("has an extensible format chunk too short for its subformat".into())
        }
        (tag, _) => tag,
    };
    let float = match (tag, bits) {
        (1, 8 | 16 | 24 | 32) => false,
        (3, 32) => true,
        _ => {
            return Err(format!(
                "holds format {tag} at {bits} bits; export it as integer PCM at 8, 16, 24 or 32 bits, or 32-bit float"
            ))
        }
    };
    if !(1..=2).contains(&channels) {
        return Err(format!(
            "has {channels} channels; export it with one or two"
        ));
    }
    if rate == 0 || u32::from(align) != u32::from(channels) * u32::from(bits / 8) {
        return Err("has a zero rate, or a block size that is not its channels' samples".into());
    }
    let width = usize::from(bits / 8);
    if data.is_empty() || data.len() % usize::from(align) != 0 {
        return Err("has a data chunk that is empty, or not whole frames".into());
    }
    let samples = data
        .chunks_exact(width)
        .map(|s| sixteen(s, bits, float))
        .collect();
    Ok(Sound {
        rate,
        channels: channels as u8,
        samples,
    })
}
