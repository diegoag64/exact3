//! Fast, deterministic LZ4-block codec for large save sections.
//! Pure safe Rust with strict bounds checking and no external dependencies.

use crate::data::DecodeError;

/// Sections smaller than this stay uncompressed so small saves keep zero overhead.
pub(crate) const MIN_BYTES: usize = 512;

/// Hard cap on decoded section size (256 MiB) to refuse hostile expansion bombs.
const MAX_DECODED: usize = 256 * 1024 * 1024;
const HASH_BITS: u32 = 12;
const HASH_SIZE: usize = 1 << HASH_BITS;
const MIN_MATCH: usize = 4;

#[inline]
fn hash4(input: &[u8], pos: usize) -> usize {
    let v = u32::from_le_bytes([input[pos], input[pos + 1], input[pos + 2], input[pos + 3]]);
    ((v.wrapping_mul(2654435761)) >> (32 - HASH_BITS)) as usize
}

/// Compresses `input` into `[raw_len_le4][lz4_block]` if it saves at least 12.5%.
pub(crate) fn compress(input: &[u8]) -> Option<Vec<u8>> {
    if input.len() < MIN_BYTES || input.len() > u32::MAX as usize {
        return None;
    }
    let limit = input.len() - (input.len() >> 3);
    let mut out = Vec::with_capacity(limit.min(input.len()));
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());

    let mut table = [u32::MAX; HASH_SIZE];
    let mut anchor = 0usize;
    let mut ip = 0usize;
    let mflimit = input.len().saturating_sub(12);
    let match_limit = input.len().saturating_sub(5);

    while ip < mflimit {
        let mut step = 1usize;
        let mut step_counter = 1usize << 6;
        let mut candidate = usize::MAX;
        let mut found = false;

        while ip < mflimit {
            let h = hash4(input, ip);
            let prev = table[h];
            table[h] = ip as u32;
            if prev != u32::MAX {
                let p = prev as usize;
                let dist = ip - p;
                if dist > 0
                    && dist <= 65535
                    && input[p] == input[ip]
                    && input[p + 1] == input[ip + 1]
                    && input[p + 2] == input[ip + 2]
                    && input[p + 3] == input[ip + 3]
                {
                    candidate = p;
                    found = true;
                    break;
                }
            }
            ip += step;
            step_counter += 1;
            step = step_counter >> 6;
        }
        if !found {
            break;
        }

        // Extend match backward if possible.
        while ip > anchor && candidate > 0 && input[ip - 1] == input[candidate - 1] {
            ip -= 1;
            candidate -= 1;
        }

        // Count match length forward.
        let mut mlen = MIN_MATCH;
        while ip + mlen < match_limit && input[candidate + mlen] == input[ip + mlen] {
            mlen += 1;
        }

        let lit_len = ip - anchor;
        let offset = (ip - candidate) as u16;
        let token_lit = lit_len.min(15) as u8;
        let token_mat = (mlen - MIN_MATCH).min(15) as u8;
        out.push((token_lit << 4) | token_mat);

        if lit_len >= 15 {
            let mut rem = lit_len - 15;
            while rem >= 255 {
                out.push(255);
                rem -= 255;
            }
            out.push(rem as u8);
        }
        out.extend_from_slice(&input[anchor..ip]);
        out.extend_from_slice(&offset.to_le_bytes());

        if mlen - MIN_MATCH >= 15 {
            let mut rem = mlen - MIN_MATCH - 15;
            while rem >= 255 {
                out.push(255);
                rem -= 255;
            }
            out.push(rem as u8);
        }

        ip += mlen;
        anchor = ip;
        if out.len() >= limit {
            return None;
        }
        if ip < mflimit {
            table[hash4(input, ip - 2)] = (ip - 2) as u32;
        }
    }

    // Emit final literals.
    let lit_len = input.len() - anchor;
    let token_lit = lit_len.min(15) as u8;
    out.push(token_lit << 4);
    if lit_len >= 15 {
        let mut rem = lit_len - 15;
        while rem >= 255 {
            out.push(255);
            rem -= 255;
        }
        out.push(rem as u8);
    }
    out.extend_from_slice(&input[anchor..]);
    (out.len() < limit).then_some(out)
}

/// Decompresses a `[raw_len_le4][lz4_block]` section with full bounds validation.
pub(crate) fn decompress(input: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let invalid = |at| DecodeError::Invalid {
        at,
        what: "valid compact save section",
    };
    if input.len() < 4 {
        return Err(invalid(0));
    }
    let expected = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    if expected > MAX_DECODED {
        return Err(invalid(0));
    }
    let mut out = Vec::with_capacity(expected.min(1 << 20));
    let mut pos = 4usize;

    while pos < input.len() {
        let token = input[pos];
        pos += 1;

        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                let extra = *input.get(pos).ok_or_else(|| invalid(pos))? as usize;
                pos += 1;
                lit_len = lit_len.checked_add(extra).ok_or_else(|| invalid(pos))?;
                if extra != 255 {
                    break;
                }
            }
        }
        let lit_end = pos.checked_add(lit_len).ok_or_else(|| invalid(pos))?;
        if lit_end > input.len() || out.len().saturating_add(lit_len) > expected {
            return Err(invalid(pos));
        }
        out.extend_from_slice(&input[pos..lit_end]);
        pos = lit_end;

        if pos == input.len() {
            if token & 0x0f != 0 {
                return Err(invalid(pos));
            }
            break;
        }
        if pos + 2 > input.len() {
            return Err(invalid(pos));
        }
        let offset = u16::from_le_bytes([input[pos], input[pos + 1]]) as usize;
        pos += 2;
        if offset == 0 || offset > out.len() {
            return Err(invalid(pos));
        }

        let mut match_len = (token & 0x0f) as usize + MIN_MATCH;
        if token & 0x0f == 15 {
            loop {
                let extra = *input.get(pos).ok_or_else(|| invalid(pos))? as usize;
                pos += 1;
                match_len = match_len.checked_add(extra).ok_or_else(|| invalid(pos))?;
                if extra != 255 {
                    break;
                }
            }
        }
        if out.len().saturating_add(match_len) > expected {
            return Err(invalid(pos));
        }
        let start = out.len() - offset;
        if offset >= match_len {
            out.extend_from_within(start..start + match_len);
        } else {
            // Overlapping copy (RLE pattern).
            for src in start..start + match_len {
                let b = out[src];
                out.push(b);
            }
        }
    }

    if out.len() != expected {
        return Err(invalid(pos));
    }
    Ok(out)
}
