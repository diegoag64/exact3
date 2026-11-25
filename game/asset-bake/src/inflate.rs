//! Inflate (RFC 1951) inside a zlib stream (RFC 1950), its checksum checked. The
//! output is bounded by what the caller expects: a stream that inflates to more,
//! or ends before it, is refused, so no file makes the tool hold more than its
//! header says.

use crate::{Seed, Seeds};

/// Bits, least significant first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
}

const TRUNCATED: &str = "its compressed data ends before its pixels do";

impl Bits<'_> {
    fn need(&mut self, n: u32) -> Result<(), &'static str> {
        while self.count < n {
            let byte = *self.data.get(self.at).ok_or(TRUNCATED)?;
            self.held |= u64::from(byte) << self.count;
            self.at += 1;
            self.count += 8;
        }
        Ok(())
    }

    fn take(&mut self, n: u32) -> Result<u32, &'static str> {
        self.need(n)?;
        let v = (self.held & ((1u64 << n) - 1)) as u32;
        self.held >>= n;
        self.count -= n;
        Ok(v)
    }
}

/// A canonical code: how many codes of each length, and the symbols in code order.
struct Huffman {
    count: [u16; 16],
    symbol: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Huffman, &'static str> {
        let mut count = [0u16; 16];
        lengths.iter().for_each(|l| count[*l as usize] += 1);
        let mut left: i32 = 1;
        for n in &count[1..] {
            left = (left << 1) - i32::from(*n);
            if left < 0 {
                return Err("a Huffman table has more codes than its lengths allow");
            }
        }
        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + count[len];
        }
        let mut symbol = vec![0; lengths.len()];
        for (s, l) in lengths.iter().enumerate().filter(|(_, l)| **l != 0) {
            symbol[offs[*l as usize] as usize] = s as u16;
            offs[*l as usize] += 1;
        }
        Ok(Huffman { count, symbol })
    }

    fn decode(&self, bits: &mut Bits) -> Result<u16, &'static str> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= bits.take(1)? as i32;
            let count = i32::from(self.count[len]);
            if code - count < first {
                return Ok(self.symbol[(index + code - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("a code its Huffman table does not hold")
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];
const MORE: &str = "its compressed data holds more than its pixels";

/// Inflates a zlib stream to exactly `expect` bytes.
pub fn zlib(data: &[u8], expect: usize, seeds: Seeds) -> Result<Vec<u8>, &'static str> {
    let [cmf, flg] = [data.first(), data.get(1)].map(|b| b.copied().unwrap_or(0));
    if cmf & 15 != 8 || cmf >> 4 > 7 || (u16::from(cmf) << 8 | u16::from(flg)) % 31 != 0 {
        return Err("its compressed data is not a zlib stream");
    }
    if flg & 0x20 != 0 {
        return Err("its compressed data names a preset dictionary");
    }
    // Grown as the stream yields bytes, so a short file that claims a large
    // picture holds no more than it inflates to.
    let mut out = Vec::new();
    let mut bits = Bits {
        data: &data[2..],
        at: 0,
        held: 0,
        count: 0,
    };
    loop {
        let last = bits.take(1)?;
        match bits.take(2)? {
            0 => stored(&mut bits, &mut out, expect)?,
            1 => {
                let mut lengths = [8u8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                let codes = (Huffman::new(&lengths)?, Huffman::new(&[5; 30])?);
                block(&mut bits, &mut out, expect, &codes)?;
            }
            2 => {
                let codes = dynamic(&mut bits)?;
                block(&mut bits, &mut out, expect, &codes)?;
            }
            _ => return Err("a deflate block of the reserved type"),
        }
        if last == 1 {
            break;
        }
    }
    if out.len() != expect {
        return Err(TRUNCATED);
    }
    let at = 2 + bits.at - (bits.count / 8) as usize;
    let sum = data.get(at..at + 4).ok_or(TRUNCATED)?;
    let adler = u32::from_be_bytes([sum[0], sum[1], sum[2], sum[3]]);
    if adler != adler32(&out) && !seeds.has(Seed::ChecksumsUnchecked) {
        return Err("its compressed data's checksum is not its data's");
    }
    Ok(out)
}

fn stored(bits: &mut Bits, out: &mut Vec<u8>, expect: usize) -> Result<(), &'static str> {
    bits.held >>= bits.count % 8;
    bits.count -= bits.count % 8;
    let (len, nlen) = (bits.take(16)?, bits.take(16)?);
    if len != !nlen & 0xffff {
        return Err("a stored block's length is not its complement's");
    }
    if out.len() + len as usize > expect {
        return Err(MORE);
    }
    for _ in 0..len {
        out.push(bits.take(8)? as u8);
    }
    Ok(())
}

fn dynamic(bits: &mut Bits) -> Result<(Huffman, Huffman), &'static str> {
    let (nlen, ndist, ncode) = (bits.take(5)? + 257, bits.take(5)? + 1, bits.take(4)? + 4);
    if nlen > 286 || ndist > 30 {
        return Err("a dynamic block with too many codes");
    }
    let mut lengths = [0u8; 19];
    for i in 0..ncode as usize {
        lengths[ORDER[i]] = bits.take(3)? as u8;
    }
    let code = Huffman::new(&lengths)?;
    let mut lengths = vec![0u8; (nlen + ndist) as usize];
    let mut i = 0;
    while i < lengths.len() {
        let symbol = code.decode(bits)?;
        let (value, repeat) = match symbol {
            0..=15 => (symbol as u8, 1),
            16 if i > 0 => (lengths[i - 1], 3 + bits.take(2)?),
            16 => return Err("a length repeated before any length"),
            17 => (0, 3 + bits.take(3)?),
            _ => (0, 11 + bits.take(7)?),
        };
        if i + repeat as usize > lengths.len() {
            return Err("a dynamic block's lengths run past its codes");
        }
        lengths[i..i + repeat as usize].fill(value);
        i += repeat as usize;
    }
    if lengths[256] == 0 {
        return Err("a dynamic block with no end code");
    }
    let (lit, dist) = lengths.split_at(nlen as usize);
    Ok((Huffman::new(lit)?, Huffman::new(dist)?))
}

fn block(
    bits: &mut Bits,
    out: &mut Vec<u8>,
    expect: usize,
    (lit, dist): &(Huffman, Huffman),
) -> Result<(), &'static str> {
    loop {
        let symbol = lit.decode(bits)? as usize;
        if symbol < 256 {
            if out.len() == expect {
                return Err(MORE);
            }
            out.push(symbol as u8);
            continue;
        }
        if symbol == 256 {
            return Ok(());
        }
        let at = symbol - 257;
        let base = *LENGTH_BASE.get(at).ok_or("a length code past the table")?;
        let len = usize::from(base) + bits.take(LENGTH_EXTRA[at].into())? as usize;
        let at = dist.decode(bits)? as usize;
        let base = *DISTANCE_BASE
            .get(at)
            .ok_or("a distance code past the table")?;
        let back = usize::from(base) + bits.take(DISTANCE_EXTRA[at].into())? as usize;
        if back > out.len() {
            return Err("a distance back past the start of its data");
        }
        if out.len() + len > expect {
            return Err(MORE);
        }
        for _ in 0..len {
            out.push(out[out.len() - back]);
        }
    }
}

pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for byte in chunk {
            a += u32::from(*byte);
            b += a;
        }
        (a, b) = (a % 65521, b % 65521);
    }
    b << 16 | a
}
