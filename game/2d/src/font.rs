//! Built-in 5x7 bitmap font for world-space numeric counters.
//!
//! Fourteen glyphs (`0`..=`9`, `-`, `.`, `:`, `%`) packed into a 70x7 RGBA
//! atlas (1,960 bytes) generated at registration. No font file and no shaping.

/// Width and height of one glyph in bitmap pixels.
pub const GLYPH_SIZE: [u32; 2] = [5, 7];

/// Width and height of the generated font atlas in pixels (14 glyphs of 5x7, 1,960 RGBA bytes).
pub const FONT_ATLAS_SIZE: [u32; 2] = [70, 7];

const GLYPHS: [char; 14] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '-', '.', ':', '%',
];

/// Seven 5-bit rows per glyph, top to bottom; bit 4 is the leftmost column.
const BITMAPS: [[u8; 7]; 14] = [
    [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E], // 0
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E], // 1
    [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F], // 2
    [0x0E, 0x11, 0x01, 0x06, 0x01, 0x11, 0x0E], // 3
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02], // 4
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E], // 5
    [0x0E, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x0E], // 6
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08], // 7
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E], // 8
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C], // 9
    [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00], // -
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C], // .
    [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00], // :
    [0x19, 0x1A, 0x04, 0x04, 0x0B, 0x13, 0x00], // %
];

/// Returns the 5x7 bitmap for one supported character, or `None` if unsupported.
/// Each byte is one row from top to bottom; bit 4 is the leftmost pixel.
pub fn glyph_bitmap(ch: char) -> Option<[u8; 7]> {
    GLYPHS.iter().position(|&c| c == ch).map(|i| BITMAPS[i])
}

pub(crate) fn glyph_char(idx: u8) -> Option<char> {
    GLYPHS.get(idx as usize).copied()
}

pub(crate) fn font_atlas_rgba() -> Vec<u8> {
    let [w, h] = FONT_ATLAS_SIZE;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for (g, rows) in BITMAPS.iter().enumerate() {
        for (y, &bits) in rows.iter().enumerate() {
            for x in 0..GLYPH_SIZE[0] as usize {
                if (bits >> (4 - x)) & 1 != 0 {
                    let at = (y * w as usize + g * GLYPH_SIZE[0] as usize + x) * 4;
                    rgba[at..at + 4].copy_from_slice(&[255; 4]);
                }
            }
        }
    }
    rgba
}

/// Formats into glyphs keyed by column from the right, including punctuation.
pub(crate) fn format_number(n: &crate::Number, ignore: bool) -> Vec<(u8, u32)> {
    let decimals = if ignore { 0 } else { n.decimals as usize };
    let mut digits = n.value.unsigned_abs().to_string();
    while digits.len() <= decimals {
        digits.insert(0, '0');
    }
    let fraction = digits.split_off(digits.len() - decimals);
    if n.minutes_seconds && !ignore {
        let seconds: u64 = digits.parse().expect("integer seconds");
        digits = format!("{}:{:02}", seconds / 60, seconds % 60);
    }
    if n.zero_pad {
        while digits.len() < n.digits as usize {
            digits.insert(0, '0');
        }
    }
    if decimals > 0 {
        digits.push('.');
        digits.push_str(&fraction);
    }
    if n.value < 0 {
        digits.insert(0, '-');
    }
    if n.percent && !ignore {
        digits.push('%');
    }
    digits
        .chars()
        .rev()
        .enumerate()
        .map(|(col, ch)| {
            (
                GLYPHS.iter().position(|&c| c == ch).expect("numeric glyph") as u8,
                col as u32,
            )
        })
        .collect()
}
