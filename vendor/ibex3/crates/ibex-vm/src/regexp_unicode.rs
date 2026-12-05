//! Compact Unicode RegExp `\p{...}` / `\P{...}` property tables backed by a
//! zero-copy O(log R) binary-search range table (`regexp_unicode_data.bin`, ~174 KiB)
//! covering all 1,714 ES2024 General Categories, Binary Properties, Scripts, and
//! Script_Extensions with O(1) ASCII bitmasks and O(log N) alias lookup.
//!

static DATA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/regexp_unicode_data.bin"));

/// Total static byte footprint of the complete ES2024 Unicode property table.
pub const UNICODE_TABLE_BYTES: usize = DATA.len();

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct UnicodeProperty(u16);

#[inline(always)]
fn rd_u16(off: usize) -> u16 {
    u16::from_le_bytes([DATA[off], DATA[off + 1]])
}

#[inline(always)]
fn rd_u32(off: usize) -> u32 {
    u32::from_le_bytes([DATA[off], DATA[off + 1], DATA[off + 2], DATA[off + 3]])
}

#[inline(always)]
fn rd_u64(off: usize) -> u64 {
    u64::from_le_bytes([
        DATA[off],
        DATA[off + 1],
        DATA[off + 2],
        DATA[off + 3],
        DATA[off + 4],
        DATA[off + 5],
        DATA[off + 6],
        DATA[off + 7],
    ])
}

#[inline(always)]
fn rd_u24(off: usize) -> u32 {
    (DATA[off] as u32) | ((DATA[off + 1] as u32) << 8) | ((DATA[off + 2] as u32) << 16)
}

impl UnicodeProperty {
    /// Parse the content inside `\p{...}` / `\P{...}` per ES2024 property & alias tables.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let num_aliases = rd_u16(2) as usize;
        let aliases_off = rd_u32(8) as usize;
        let needle = spec.as_bytes();
        let mut lo = 0usize;
        let mut hi = num_aliases;
        while lo < hi {
            let mid = lo + ((hi - lo) >> 1);
            let entry = aliases_off + mid * 8;
            let name_off = rd_u32(entry) as usize;
            let name_len = rd_u16(entry + 4) as usize;
            let name = &DATA[name_off..name_off + name_len];
            match name.cmp(needle) {
                core::cmp::Ordering::Equal => return Ok(Self(rd_u16(entry + 6))),
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Greater => hi = mid,
            }
        }
        Err(format!("Unknown Unicode property \\p{{{spec}}} in RegExp"))
    }

    /// Test whether Unicode code point `cp` satisfies this property in O(1) ASCII / O(log R) non-ASCII.
    #[inline]
    pub fn matches(self, cp: u32) -> bool {
        if cp > 0x10_FFFF {
            return false;
        }
        let sets_off = rd_u32(4) as usize;
        let entry = sets_off + (self.0 as usize) * 24;
        if cp < 128 {
            let mask = if cp < 64 {
                rd_u64(entry)
            } else {
                rd_u64(entry + 8)
            };
            return ((mask >> (cp & 63)) & 1) != 0;
        }
        let blob_off = rd_u32(entry + 16) as usize;
        let count = rd_u32(entry + 20) as usize;
        let mut lo = 0usize;
        let mut hi = count;
        while lo < hi {
            let mid = lo + ((hi - lo) >> 1);
            let p = blob_off + mid * 6;
            let r_lo = rd_u24(p);
            if cp < r_lo {
                hi = mid;
            } else {
                let r_hi = rd_u24(p + 3);
                if cp <= r_hi {
                    return true;
                }
                lo = mid + 1;
            }
        }
        false
    }

    /// Match this property (with optional `\P` negation) under `/iu` Unicode simple case-folding:
    /// per ES2024, `\P{X}` complements BEFORE case closure, so `cp` matches iff `cp` or any
    /// simple-case-folding equivalent `x` satisfies `self.matches(x) != negated`.
    #[inline]
    pub fn matches_with_case(self, cp: u32, negated: bool, icase: bool) -> bool {
        if self.matches(cp) != negated {
            return true;
        }
        if !icase {
            return false;
        }
        let special: &[u32] = match cp {
            0x0053 | 0x0073 | 0x017F => &[0x0053, 0x0073, 0x017F],
            0x004B | 0x006B | 0x212A => &[0x004B, 0x006B, 0x212A],
            0x00C5 | 0x00E5 | 0x212B => &[0x00C5, 0x00E5, 0x212B],
            0x01C4..=0x01C6 => &[0x01C4, 0x01C5, 0x01C6],
            0x01C7..=0x01C9 => &[0x01C7, 0x01C8, 0x01C9],
            0x01CA..=0x01CC => &[0x01CA, 0x01CB, 0x01CC],
            0x01F1..=0x01F3 => &[0x01F1, 0x01F2, 0x01F3],
            0x0392 | 0x03B2 | 0x03D0 => &[0x0392, 0x03B2, 0x03D0],
            0x0395 | 0x03B5 | 0x03F5 => &[0x0395, 0x03B5, 0x03F5],
            0x0398 | 0x03B8 | 0x03D1 | 0x03F4 => &[0x0398, 0x03B8, 0x03D1, 0x03F4],
            0x0399 | 0x03B9 | 0x1FBE => &[0x0399, 0x03B9, 0x1FBE],
            0x039A | 0x03BA | 0x03F0 => &[0x039A, 0x03BA, 0x03F0],
            0x039C | 0x03BC | 0x00B5 => &[0x039C, 0x03BC, 0x00B5],
            0x03A0 | 0x03C0 | 0x03D6 => &[0x03A0, 0x03C0, 0x03D6],
            0x03A1 | 0x03C1 | 0x03F1 => &[0x03A1, 0x03C1, 0x03F1],
            0x03A3 | 0x03C3 | 0x03C2 => &[0x03A3, 0x03C3, 0x03C2],
            0x03A6 | 0x03C6 | 0x03D5 => &[0x03A6, 0x03C6, 0x03D5],
            0x03A9 | 0x03C9 | 0x2126 => &[0x03A9, 0x03C9, 0x2126],
            0x1E60 | 0x1E61 | 0x1E9B => &[0x1E60, 0x1E61, 0x1E9B],
            _ => &[],
        };
        if !special.is_empty() {
            return special.iter().any(|&v| self.matches(v) != negated);
        }
        if (0x1F80..=0x1FAF).contains(&cp) {
            let peer = if ((cp - 0x1F80) & 0xF) < 8 {
                cp + 8
            } else {
                cp - 8
            };
            if self.matches(peer) != negated {
                return true;
            }
        }
        let Some(ch) = char::from_u32(cp) else {
            return false;
        };
        let mut lo = ch.to_lowercase();
        if let (Some(c1), None) = (lo.next(), lo.next()) {
            let v = c1 as u32;
            if v != cp && self.matches(v) != negated {
                return true;
            }
        }
        let mut up = ch.to_uppercase();
        if let (Some(c1), None) = (up.next(), up.next()) {
            let v = c1 as u32;
            if v != cp && self.matches(v) != negated {
                return true;
            }
        }
        false
    }
}
