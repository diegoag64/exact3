//! Built-in 5x7 bitmap font for world-space counters and short labels.
//!
//! Fourteen glyphs (`0`..=`9`, `-`, `.`, `:`, `%`) packed into a 70x7 RGBA
//! atlas (1,960 bytes) generated at registration. No font file and no shaping.

/// Width and height of one glyph in bitmap pixels.
pub const GLYPH_SIZE: [u32; 2] = [5, 7];

pub(crate) const LINE_HEIGHT: f32 = 8.0;
pub(crate) const BASELINE: f32 = 7.0;

/// Places the bottom-left of a glyph from its baseline pen and baked metrics.
pub(crate) fn place_glyph(
    scale: f32,
    baseline: f32,
    pen: exact_game_core::math::Vec2,
    glyph: &crate::Glyph,
) -> exact_game_core::math::Vec2 {
    exact_game_core::math::Vec2::new(
        (pen.x + glyph.offset.x) * scale,
        pen.y + (baseline - glyph.offset.y - glyph.cell[3] as f32) * scale,
    )
}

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

// Printable ASCII in code-point order. Five low bits of each row are pixels.
const ASCII_BITMAPS: [[u8; 7]; 95] = [
    [0, 0, 0, 0, 0, 0, 0],
    [4, 4, 4, 4, 4, 0, 4],
    [10, 10, 10, 0, 0, 0, 0],
    [10, 31, 10, 10, 31, 10, 0],
    [4, 15, 20, 14, 5, 30, 4],
    [25, 26, 4, 4, 11, 19, 0],
    [12, 18, 20, 8, 21, 18, 13],
    [4, 4, 8, 0, 0, 0, 0],
    [2, 4, 8, 8, 8, 4, 2],
    [8, 4, 2, 2, 2, 4, 8],
    [0, 4, 21, 14, 21, 4, 0],
    [0, 4, 4, 31, 4, 4, 0],
    [0, 0, 0, 0, 4, 4, 8],
    [0, 0, 0, 31, 0, 0, 0],
    [0, 0, 0, 0, 0, 12, 12],
    [1, 2, 4, 8, 16, 0, 0],
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 6, 8, 16, 31],
    [14, 17, 1, 6, 1, 17, 14],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 30, 1, 1, 17, 14],
    [14, 16, 30, 17, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 2, 12],
    [0, 12, 12, 0, 12, 12, 0],
    [0, 12, 12, 0, 12, 12, 16],
    [2, 4, 8, 16, 8, 4, 2],
    [0, 0, 31, 0, 31, 0, 0],
    [8, 4, 2, 1, 2, 4, 8],
    [14, 17, 1, 2, 4, 0, 4],
    [14, 17, 23, 21, 23, 16, 14],
    [14, 17, 17, 31, 17, 17, 17],
    [30, 17, 17, 30, 17, 17, 30],
    [14, 17, 16, 16, 16, 17, 14],
    [30, 17, 17, 17, 17, 17, 30],
    [31, 16, 16, 30, 16, 16, 31],
    [31, 16, 16, 30, 16, 16, 16],
    [14, 17, 16, 23, 17, 17, 15],
    [17, 17, 17, 31, 17, 17, 17],
    [14, 4, 4, 4, 4, 4, 14],
    [7, 2, 2, 2, 2, 18, 12],
    [17, 18, 20, 24, 20, 18, 17],
    [16, 16, 16, 16, 16, 16, 31],
    [17, 27, 21, 21, 17, 17, 17],
    [17, 25, 21, 19, 17, 17, 17],
    [14, 17, 17, 17, 17, 17, 14],
    [30, 17, 17, 30, 16, 16, 16],
    [14, 17, 17, 17, 21, 18, 13],
    [30, 17, 17, 30, 20, 18, 17],
    [15, 16, 16, 14, 1, 1, 30],
    [31, 4, 4, 4, 4, 4, 4],
    [17, 17, 17, 17, 17, 17, 14],
    [17, 17, 17, 17, 17, 10, 4],
    [17, 17, 17, 21, 21, 21, 10],
    [17, 17, 10, 4, 10, 17, 17],
    [17, 17, 10, 4, 4, 4, 4],
    [31, 1, 2, 4, 8, 16, 31],
    [14, 8, 8, 8, 8, 8, 14],
    [16, 8, 4, 2, 1, 0, 0],
    [14, 2, 2, 2, 2, 2, 14],
    [4, 10, 17, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 31],
    [8, 4, 2, 0, 0, 0, 0],
    [0, 0, 14, 1, 15, 17, 15],
    [16, 16, 30, 17, 17, 17, 30],
    [0, 0, 14, 16, 16, 17, 14],
    [1, 1, 15, 17, 17, 17, 15],
    [0, 0, 14, 17, 31, 16, 14],
    [6, 9, 8, 28, 8, 8, 8],
    [0, 0, 15, 17, 15, 1, 14],
    [16, 16, 30, 17, 17, 17, 17],
    [4, 0, 12, 4, 4, 4, 14],
    [2, 0, 6, 2, 2, 18, 12],
    [16, 16, 18, 20, 24, 20, 18],
    [12, 4, 4, 4, 4, 4, 14],
    [0, 0, 26, 21, 21, 21, 21],
    [0, 0, 30, 17, 17, 17, 17],
    [0, 0, 14, 17, 17, 17, 14],
    [0, 0, 30, 17, 30, 16, 16],
    [0, 0, 15, 17, 15, 1, 1],
    [0, 0, 22, 25, 16, 16, 16],
    [0, 0, 15, 16, 14, 1, 30],
    [8, 8, 28, 8, 8, 9, 6],
    [0, 0, 17, 17, 17, 19, 13],
    [0, 0, 17, 17, 17, 10, 4],
    [0, 0, 17, 17, 21, 21, 10],
    [0, 0, 17, 10, 4, 10, 17],
    [0, 0, 17, 17, 15, 1, 14],
    [0, 0, 31, 2, 4, 8, 31],
    [2, 4, 4, 8, 4, 4, 2],
    [4, 4, 4, 0, 4, 4, 4],
    [8, 4, 4, 2, 4, 4, 8],
    [0, 0, 8, 21, 2, 0, 0],
];

/// Computes the built-in printable-ASCII metrics; no metrics table is stored.
pub fn builtin_glyph(ch: char) -> Option<crate::Glyph> {
    let index = (ch as u32).checked_sub(32)?;
    (index < 95).then(|| {
        crate::Glyph::new(
            ch,
            [index * 5, 0, 5, 7],
            6.0,
            exact_game_core::math::Vec2::ZERO,
        )
    })
}

#[cfg(debug_assertions)]
pub(crate) fn seed_advance(mut glyph: crate::Glyph, advance: Option<f32>) -> crate::Glyph {
    if let Some(advance) = advance {
        glyph.advance = advance;
    }
    glyph
}

/// Returns the built-in printable-ASCII bitmap, or `None` outside that set.
pub fn builtin_glyph_bitmap(ch: char) -> Option<[u8; 7]> {
    let index = (ch as u32).checked_sub(32)? as usize;
    ASCII_BITMAPS.get(index).copied()
}
pub(crate) const ASCII_ATLAS_SIZE: [u32; 2] = [95 * 5, 7];
fn raster_atlas(bitmaps: &[[u8; 7]]) -> Vec<u8> {
    let w = bitmaps.len() * GLYPH_SIZE[0] as usize;
    let mut rgba = vec![0u8; w * GLYPH_SIZE[1] as usize * 4];
    for (g, rows) in bitmaps.iter().enumerate() {
        for (y, &bits) in rows.iter().enumerate() {
            for x in 0..GLYPH_SIZE[0] as usize {
                if (bits >> (4 - x)) & 1 != 0 {
                    let at = (y * w + g * GLYPH_SIZE[0] as usize + x) * 4;
                    rgba[at..at + 4].copy_from_slice(&[255; 4]);
                }
            }
        }
    }
    rgba
}
pub(crate) fn ascii_atlas_rgba() -> Vec<u8> {
    raster_atlas(&ASCII_BITMAPS)
}

pub(crate) fn ascii_set() -> crate::GlyphSet {
    crate::GlyphSet::new(
        crate::GlyphSetId::BUILTIN,
        ASCII_ATLAS_SIZE,
        ascii_atlas_rgba(),
        LINE_HEIGHT,
        BASELINE,
        '?',
        (32..=126)
            .map(|code| builtin_glyph(char::from_u32(code).unwrap()).unwrap())
            .collect(),
    )
}

/// Returns the 5x7 bitmap for one supported character, or `None` if unsupported.
/// Each byte is one row from top to bottom; bit 4 is the leftmost pixel.
pub fn glyph_bitmap(ch: char) -> Option<[u8; 7]> {
    GLYPHS.iter().position(|&c| c == ch).map(|i| BITMAPS[i])
}

pub(crate) fn glyph_char(idx: u8) -> Option<char> {
    GLYPHS.get(idx as usize).copied()
}

pub(crate) fn font_atlas_rgba() -> Vec<u8> {
    raster_atlas(&BITMAPS)
}

fn push_u64_rev(out: &mut Vec<u8>, mut value: u64) {
    loop {
        out.push((value % 10) as u8);
        value /= 10;
        if value == 0 {
            break;
        }
    }
}

/// Formats into glyphs keyed by column from the right, including punctuation.
pub(crate) fn format_number(n: &crate::Number, ignore: bool) -> Vec<(u8, u32)> {
    let decimals = if ignore { 0 } else { n.decimals as usize };
    let mut rev = Vec::new();
    if n.percent && !ignore {
        rev.push(13);
    }
    let mut whole = n.value.unsigned_abs();
    if decimals > 0 {
        for _ in 0..decimals {
            rev.push((whole % 10) as u8);
            whole /= 10;
        }
        rev.push(11);
    }
    let int_start = rev.len();
    if n.minutes_seconds && !ignore {
        let secs = whole % 60;
        rev.push((secs % 10) as u8);
        rev.push((secs / 10) as u8);
        rev.push(12);
        push_u64_rev(&mut rev, whole / 60);
    } else {
        push_u64_rev(&mut rev, whole);
    }
    if n.zero_pad {
        while rev.len() - int_start < n.digits as usize {
            rev.push(0);
        }
    }
    if n.value < 0 {
        rev.push(10);
    }
    let mut out = Vec::with_capacity(rev.len());
    for (col, glyph) in rev.into_iter().enumerate() {
        out.push((glyph, col as u32));
    }
    out
}
