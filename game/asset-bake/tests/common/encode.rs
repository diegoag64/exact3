//! Test-only encoders: PNG at every colour type and depth, each row under one of
//! the five filters, compressed by stored, fixed or dynamic deflate blocks; and
//! WAV in every format the decoder reads. Nothing the tool links.

#![allow(dead_code)]

use exact_game_asset_bake::inflate::adler32;
use exact_game_asset_bake::png::{crc32, paeth};

/// How a stream is compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deflate {
    Stored,
    Fixed,
    Dynamic,
}

struct BitWriter {
    out: Vec<u8>,
    held: u64,
    count: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, n: u32) {
        self.held |= u64::from(value) << self.count;
        self.count += n;
        while self.count >= 8 {
            self.out.push(self.held as u8);
            self.held >>= 8;
            self.count -= 8;
        }
    }

    /// A Huffman code, most significant bit first.
    fn code(&mut self, code: u32, len: u32) {
        let reversed = (0..len).fold(0, |r, i| r | ((code >> i) & 1) << (len - 1 - i));
        self.put(reversed, len);
    }

    fn align(&mut self) {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
    }
}

#[derive(Clone, Copy)]
enum Token {
    Literal(u8),
    Copy(u16, u16),
}

/// Greedy LZ77 over a 32 KiB window, the last position of each three bytes.
fn tokens(data: &[u8]) -> Vec<Token> {
    let mut last = std::collections::HashMap::new();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < data.len() {
        let key = data.get(i..i + 3);
        let found = key
            .and_then(|k| last.get(k).copied())
            .filter(|p: &usize| i - p <= 32_768);
        let len = found.map_or(0, |p| {
            (0..258.min(data.len() - i))
                .take_while(|n| data[p + n] == data[i + n])
                .count()
        });
        if let Some(k) = key {
            last.insert(k, i);
        }
        if len >= 3 {
            out.push(Token::Copy(len as u16, (i - found.unwrap()) as u16));
            for j in i + 1..i + len {
                if let Some(k) = data.get(j..j + 3) {
                    last.insert(k, j);
                }
            }
            i += len;
        } else {
            out.push(Token::Literal(data[i]));
            i += 1;
        }
    }
    out
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];

fn extra(base: &[u16], v: u16) -> (usize, u32, u32) {
    const LENGTH_EXTRA: [u32; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    let i = base.iter().rposition(|b| *b <= v).unwrap();
    let bits = match base.len() {
        29 => LENGTH_EXTRA[i],
        _ => (i as u32).saturating_sub(2) / 2,
    };
    (i, (v - base[i]) as u32, bits)
}

/// Code lengths of at most `limit` bits for `freq`: Huffman's, with frequencies
/// halved until the longest fits.
fn lengths(freq: &[u32], limit: u32) -> Vec<u8> {
    let mut f: Vec<u64> = freq.iter().map(|x| u64::from(*x)).collect();
    loop {
        let mut nodes: Vec<(u64, Vec<usize>)> = (f.iter().enumerate())
            .filter(|(_, x)| **x > 0)
            .map(|(s, x)| (*x, vec![s]))
            .collect();
        let mut len = vec![0u8; f.len()];
        if nodes.len() == 1 {
            len[nodes[0].1[0]] = 1;
            return len;
        }
        while nodes.len() > 1 {
            nodes.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
            let (a, b) = (nodes.pop().unwrap(), nodes.pop().unwrap());
            a.1.iter().chain(&b.1).for_each(|s| len[*s] += 1);
            nodes.push((a.0 + b.0, [a.1, b.1].concat()));
        }
        if len.iter().all(|l| u32::from(*l) <= limit) {
            return len;
        }
        f.iter_mut()
            .filter(|x| **x > 0)
            .for_each(|x| *x = x.div_ceil(2));
    }
}

/// Canonical codes from lengths (RFC 1951 §3.2.2).
fn codes(lengths: &[u8]) -> Vec<u32> {
    let mut count = [0u32; 16];
    lengths
        .iter()
        .filter(|l| **l > 0)
        .for_each(|l| count[*l as usize] += 1);
    let (mut next, mut code) = ([0u32; 16], 0);
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|l| {
            let c = next[*l as usize];
            next[*l as usize] += 1;
            c
        })
        .collect()
}

fn write_tokens(w: &mut BitWriter, toks: &[Token], lit: (&[u8], &[u32]), dist: (&[u8], &[u32])) {
    for t in toks {
        match *t {
            Token::Literal(b) => w.code(lit.1[b as usize], lit.0[b as usize].into()),
            Token::Copy(len, back) => {
                let (i, v, n) = extra(&LENGTH_BASE, len);
                w.code(lit.1[257 + i], lit.0[257 + i].into());
                w.put(v, n);
                let (i, v, n) = extra(&DISTANCE_BASE, back);
                w.code(dist.1[i], dist.0[i].into());
                w.put(v, n);
            }
        }
    }
    w.code(lit.1[256], lit.0[256].into());
}

/// A zlib stream of `data`.
pub fn zlib(data: &[u8], mode: Deflate) -> Vec<u8> {
    let mut w = BitWriter {
        out: vec![0x78, 0x9c],
        held: 0,
        count: 0,
    };
    match mode {
        Deflate::Stored => {
            let chunks: Vec<&[u8]> = data.chunks(65_535).collect();
            let chunks = if chunks.is_empty() {
                vec![&data[..0]]
            } else {
                chunks
            };
            for (i, c) in chunks.iter().enumerate() {
                w.put((i + 1 == chunks.len()) as u32, 1);
                w.put(0, 2);
                w.align();
                w.put(c.len() as u32, 16);
                w.put(!(c.len() as u32) & 0xffff, 16);
                c.iter().for_each(|b| w.put((*b).into(), 8));
            }
        }
        Deflate::Fixed => {
            w.put(1, 1);
            w.put(1, 2);
            let mut lit = vec![8u8; 288];
            lit[144..256].fill(9);
            lit[256..280].fill(7);
            let dist = vec![5u8; 30];
            let (lc, dc) = (codes(&lit), codes(&dist));
            write_tokens(&mut w, &tokens(data), (&lit, &lc), (&dist, &dc));
        }
        Deflate::Dynamic => {
            let toks = tokens(data);
            let (mut lf, mut df) = (vec![0u32; 286], vec![0u32; 30]);
            lf[256] = 1;
            for t in &toks {
                match *t {
                    Token::Literal(b) => lf[b as usize] += 1,
                    Token::Copy(len, back) => {
                        lf[257 + extra(&LENGTH_BASE, len).0] += 1;
                        df[extra(&DISTANCE_BASE, back).0] += 1;
                    }
                }
            }
            if df.iter().all(|x| *x == 0) {
                df[0] = 1;
            }
            let (lit, dist) = (lengths(&lf, 15), lengths(&df, 15));
            let all: Vec<u8> = lit.iter().chain(&dist).copied().collect();
            // Code lengths, runs of zeros by 17 and 18 and repeats by 16.
            let mut rle: Vec<(u8, u32, u32)> = Vec::new();
            let mut i = 0;
            while i < all.len() {
                let run = all[i..].iter().take_while(|l| **l == all[i]).count();
                match (all[i], run) {
                    (0, 11..) => {
                        (
                            rle.push((18, run.min(138) as u32 - 11, 7)),
                            i += run.min(138),
                        )
                            .1
                    }
                    (0, 3..) => (rle.push((17, run as u32 - 3, 3)), i += run).1,
                    (l, 4..) => {
                        rle.push((l, 0, 0));
                        let n = (run - 1).min(6);
                        rle.push((16, n as u32 - 3, 2));
                        i += 1 + n;
                    }
                    (l, _) => (rle.push((l, 0, 0)), i += 1).1,
                }
            }
            let mut cf = vec![0u32; 19];
            rle.iter().for_each(|(s, ..)| cf[*s as usize] += 1);
            let cl = lengths(&cf, 7);
            let cc = codes(&cl);
            const ORDER: [usize; 19] = [
                16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
            ];
            let ncode = 4.max(19 - ORDER.iter().rev().take_while(|o| cl[**o] == 0).count());
            w.put(1, 1);
            w.put(2, 2);
            w.put(286 - 257, 5);
            w.put(30 - 1, 5);
            w.put(ncode as u32 - 4, 4);
            ORDER[..ncode].iter().for_each(|o| w.put(cl[*o].into(), 3));
            for (s, v, n) in rle {
                w.code(cc[s as usize], cl[s as usize].into());
                w.put(v, n);
            }
            let (lc, dc) = (codes(&lit), codes(&dist));
            write_tokens(&mut w, &toks, (&lit, &lc), (&dist, &dc));
        }
    }
    w.align();
    w.out.extend(adler32(data).to_be_bytes());
    w.out
}

/// A chunk: its length, type, data and checksum.
pub fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(data);
    out.extend(crc32(&[kind, data]).to_be_bytes());
    out
}

/// A PNG: `samples` holds each pixel's channels at `depth` bits, row by row.
/// Row `y` is filtered by type `y % 5`, and the data split across two `IDAT`s.
pub struct Png<'a> {
    pub width: u32,
    pub height: u32,
    pub colour: u8,
    pub depth: u8,
    pub samples: &'a [u16],
    pub palette: &'a [[u8; 3]],
    pub trns: Option<&'a [u8]>,
    pub deflate: Deflate,
}

pub fn channels(colour: u8) -> usize {
    [1, 0, 3, 1, 2, 0, 4][colour as usize]
}

/// The filtered scanlines, before compression.
pub fn scanlines(p: &Png) -> Vec<u8> {
    let n = channels(p.colour);
    let bits = n * p.depth as usize;
    let stride = (p.width as usize * bits).div_ceil(8);
    let bpp = bits.div_ceil(8);
    let mut prior = vec![0u8; stride];
    let mut out = Vec::new();
    for y in 0..p.height as usize {
        let mut line = vec![0u8; stride];
        for i in 0..p.width as usize * n {
            let v = p.samples[y * p.width as usize * n + i];
            match p.depth {
                16 => line[2 * i..2 * i + 2].copy_from_slice(&v.to_be_bytes()),
                8 => line[i] = v as u8,
                d => {
                    let bit = i * d as usize;
                    line[bit / 8] |= (v as u8) << (8 - d as usize - bit % 8);
                }
            }
        }
        let filter = (y % 5) as u8;
        out.push(filter);
        for i in 0..stride {
            let (a, b) = (if i >= bpp { line[i - bpp] } else { 0 }, prior[i]);
            let c = if i >= bpp { prior[i - bpp] } else { 0 };
            let predict = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                _ => paeth(a, b, c),
            };
            out.push(line[i].wrapping_sub(predict));
        }
        prior = line;
    }
    out
}

pub fn png(p: &Png) -> Vec<u8> {
    let mut header = p.width.to_be_bytes().to_vec();
    header.extend(p.height.to_be_bytes());
    header.extend([p.depth, p.colour, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    out.extend(chunk(b"IHDR", &header));
    if !p.palette.is_empty() {
        out.extend(chunk(b"PLTE", &p.palette.concat()));
    }
    if let Some(t) = p.trns {
        out.extend(chunk(b"tRNS", t));
    }
    out.extend(chunk(
        b"tEXt",
        b"Comment\0an ancillary chunk the decoder passes over",
    ));
    let data = zlib(&scanlines(p), p.deflate);
    let half = data.len() / 2;
    out.extend(chunk(b"IDAT", &data[..half]));
    out.extend(chunk(b"IDAT", &data[half..]));
    out.extend(chunk(b"IEND", &[]));
    out
}

/// An RGBA8 picture as a PNG, the dynamic encoding.
pub fn rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let samples: Vec<u16> = rgba.iter().map(|b| u16::from(*b)).collect();
    png(&Png {
        width,
        height,
        colour: 6,
        depth: 8,
        samples: &samples,
        palette: &[],
        trns: None,
        deflate: Deflate::Dynamic,
    })
}

/// A WAV of `format` (1 integer, 3 float) at `bits`, its data `frames` frames.
pub fn wav(format: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
    let align = channels * bits / 8;
    let mut fmt = format.to_le_bytes().to_vec();
    fmt.extend(channels.to_le_bytes());
    fmt.extend(rate.to_le_bytes());
    fmt.extend((rate * u32::from(align)).to_le_bytes());
    fmt.extend(align.to_le_bytes());
    fmt.extend(bits.to_le_bytes());
    let mut body = b"WAVE".to_vec();
    for (id, chunk) in [
        (b"fmt ", &fmt[..]),
        (b"LIST", &b"INFOpad"[..]),
        (b"data", data),
    ] {
        body.extend(id);
        body.extend((chunk.len() as u32).to_le_bytes());
        body.extend(chunk);
        if chunk.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut out = b"RIFF".to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

/// RGBA8 scanlines, each row under the filter whose bytes, read as signed, sum
/// smallest: the choice PNG's reference encoder makes.
pub fn adaptive_scanlines(width: u32, rgba: &[u8]) -> Vec<u8> {
    let stride = width as usize * 4;
    let mut prior = vec![0u8; stride];
    let mut out = Vec::new();
    for line in rgba.chunks_exact(stride) {
        let filtered = |f: u8| -> Vec<u8> {
            (0..stride)
                .map(|i| {
                    let (a, b) = (if i >= 4 { line[i - 4] } else { 0 }, prior[i]);
                    let c = if i >= 4 { prior[i - 4] } else { 0 };
                    let p = [
                        0,
                        a,
                        b,
                        ((u16::from(a) + u16::from(b)) / 2) as u8,
                        paeth(a, b, c),
                    ];
                    line[i].wrapping_sub(p[f as usize])
                })
                .collect()
        };
        let cost = |row: &[u8]| {
            row.iter()
                .map(|b| u32::from((*b as i8).unsigned_abs()))
                .sum::<u32>()
        };
        let best = (0..5)
            .map(|f| (f, filtered(f)))
            .min_by_key(|(_, r)| cost(r))
            .unwrap();
        out.push(best.0);
        out.extend(best.1);
        prior = line.to_vec();
    }
    out
}

/// A PNG of RGBA8 `rgba` whose image data is `stream`, a zlib stream of its
/// scanlines.
pub fn png_of_stream(width: u32, height: u32, stream: &[u8]) -> Vec<u8> {
    let mut header = width.to_be_bytes().to_vec();
    header.extend(height.to_be_bytes());
    header.extend([8, 6, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    out.extend(chunk(b"IHDR", &header));
    out.extend(chunk(b"IDAT", stream));
    out.extend(chunk(b"IEND", &[]));
    out
}
