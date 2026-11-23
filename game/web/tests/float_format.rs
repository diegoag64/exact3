//! Differential reference for Rust `f32`/`f64` `Debug` and `Display` formatting.
//! Verifies `tests/float-fixture.json` matches the compiler's own formatting.

use std::fmt::Write as _;

const F32_BULK_SEED: u64 = 0x6578_6163_7433_6633;
const F64_BULK_SEED: u64 = 0x6578_6163_7433_6636;
const BULK_COUNT: usize = 100_000;

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Minimal FIPS 180-4 SHA-256 for digesting bulk differential output with zero extra crates.
struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    len: usize,
    total: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0; 64],
            len: 0,
            total: 0,
        }
    }

    fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for (&k, word) in Self::K.iter().zip(w) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total += data.len() as u64;
        if self.len > 0 {
            let take = (64 - self.len).min(data.len());
            self.buf[self.len..self.len + take].copy_from_slice(&data[..take]);
            self.len += take;
            data = &data[take..];
            if self.len == 64 {
                let block = self.buf;
                Self::compress(&mut self.h, &block);
                self.len = 0;
            }
        }
        while data.len() >= 64 {
            let block: &[u8; 64] = data[..64].try_into().unwrap();
            Self::compress(&mut self.h, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.len = data.len();
        }
    }

    fn finish_hex(mut self) -> String {
        let bits = self.total * 8;
        self.update(&[0x80]);
        if self.len > 56 {
            let pad = [0u8; 64];
            self.update(&pad[..64 - self.len]);
        }
        let pad = [0u8; 56];
        self.update(&pad[..56 - self.len]);
        self.update(&bits.to_be_bytes());
        let mut out = String::with_capacity(64);
        for word in self.h {
            let _ = write!(out, "{word:08x}");
        }
        out
    }
}

fn named_f32_cases() -> Vec<(&'static str, u32)> {
    let lo_thresh = 1e-4_f32.to_bits();
    let hi_thresh = 1e16_f32.to_bits();
    vec![
        ("asymmetric_pow2_0f800000", 0x0f80_0000),
        ("asymmetric_pow2_neg_0f800000", 0x8f80_0000),
        ("asymmetric_pow2_6b000000", 0x6b00_0000),
        ("asymmetric_pow2_neg_6b000000", 0xeb00_0000),
        ("asymmetric_pow2_6c800000", 0x6c80_0000),
        ("asymmetric_pow2_neg_6c800000", 0xec80_0000),
        ("pos_zero", 0x0000_0000),
        ("neg_zero", 0x8000_0000),
        ("pos_inf", 0x7f80_0000),
        ("neg_inf", 0xff80_0000),
        ("qnan_pos", 0x7fc0_0000),
        ("qnan_neg", 0xffc0_0000),
        ("snan_min", 0x7f80_0001),
        ("nan_max_payload", 0xffff_ffff),
        ("subnormal_min_pos", 0x0000_0001),
        ("subnormal_min_neg", 0x8000_0001),
        ("subnormal_2", 0x0000_0002),
        ("subnormal_3", 0x0000_0003),
        ("subnormal_max_pos", 0x007f_ffff),
        ("subnormal_max_neg", 0x807f_ffff),
        ("min_positive", f32::MIN_POSITIVE.to_bits()),
        ("min_positive_next", f32::MIN_POSITIVE.to_bits() + 1),
        ("neg_min_positive", (-f32::MIN_POSITIVE).to_bits()),
        ("max_prev", f32::MAX.to_bits() - 1),
        ("max", f32::MAX.to_bits()),
        ("min", f32::MIN.to_bits()),
        ("one", 1.0_f32.to_bits()),
        ("neg_one", (-1.0_f32).to_bits()),
        ("tenth", 0.1_f32.to_bits()),
        ("epsilon", f32::EPSILON.to_bits()),
        ("neg_1e_30", (-1e-30_f32).to_bits()),
        ("thresh_lo_prev", lo_thresh - 1),
        ("thresh_lo", lo_thresh),
        ("thresh_lo_next", lo_thresh + 1),
        ("neg_thresh_lo_prev", (lo_thresh - 1) | 0x8000_0000),
        ("neg_thresh_lo", lo_thresh | 0x8000_0000),
        ("neg_thresh_lo_next", (lo_thresh + 1) | 0x8000_0000),
        ("thresh_hi_prev", hi_thresh - 1),
        ("thresh_hi", hi_thresh),
        ("thresh_hi_next", hi_thresh + 1),
        ("neg_thresh_hi_prev", (hi_thresh - 1) | 0x8000_0000),
        ("neg_thresh_hi", hi_thresh | 0x8000_0000),
        ("neg_thresh_hi_next", (hi_thresh + 1) | 0x8000_0000),
    ]
}

fn named_f64_cases() -> Vec<(&'static str, u64)> {
    let lo_thresh = 1e-4_f64.to_bits();
    let hi_thresh = 1e16_f64.to_bits();
    // Exact 1.00000762939453125 (1 + 2^-17), halfway between 1.0000076293945312 and ...5313.
    let tie: u64 = 0x3ff0_0008_0000_0000;
    assert_eq!(f64::from_bits(tie), 1.0 + 1.0 / 131_072.0);
    let e23 = 1e23_f64.to_bits();
    vec![
        ("tie_1_plus_2m17", tie),
        ("tie_1_plus_2m17_neg", tie | 0x8000_0000_0000_0000),
        ("tie_1_plus_2m17_prev", tie - 1),
        ("tie_1_plus_2m17_next", tie + 1),
        ("pos_zero", 0x0000_0000_0000_0000),
        ("neg_zero", 0x8000_0000_0000_0000),
        ("pos_inf", 0x7ff0_0000_0000_0000),
        ("neg_inf", 0xfff0_0000_0000_0000),
        ("qnan_pos", 0x7ff8_0000_0000_0000),
        ("qnan_neg", 0xfff8_0000_0000_0000),
        ("snan_min", 0x7ff0_0000_0000_0001),
        ("nan_max_payload", 0xffff_ffff_ffff_ffff),
        ("subnormal_min_pos", 0x0000_0000_0000_0001),
        ("subnormal_min_neg", 0x8000_0000_0000_0001),
        ("subnormal_2", 0x0000_0000_0000_0002),
        ("subnormal_3", 0x0000_0000_0000_0003),
        ("subnormal_max_pos", 0x000f_ffff_ffff_ffff),
        ("subnormal_max_neg", 0x800f_ffff_ffff_ffff),
        ("min_positive", f64::MIN_POSITIVE.to_bits()),
        ("min_positive_next", f64::MIN_POSITIVE.to_bits() + 1),
        ("neg_min_positive", (-f64::MIN_POSITIVE).to_bits()),
        ("max_prev", f64::MAX.to_bits() - 1),
        ("max", f64::MAX.to_bits()),
        ("min", f64::MIN.to_bits()),
        ("one", 1.0_f64.to_bits()),
        ("neg_one", (-1.0_f64).to_bits()),
        ("tenth", 0.1_f64.to_bits()),
        ("epsilon", f64::EPSILON.to_bits()),
        ("pow10_23_prev", e23 - 1),
        ("pow10_23", e23),
        ("pow10_23_next", e23 + 1),
        ("thresh_lo_prev", lo_thresh - 1),
        ("thresh_lo", lo_thresh),
        ("thresh_lo_next", lo_thresh + 1),
        (
            "neg_thresh_lo_prev",
            (lo_thresh - 1) | 0x8000_0000_0000_0000,
        ),
        ("neg_thresh_lo", lo_thresh | 0x8000_0000_0000_0000),
        (
            "neg_thresh_lo_next",
            (lo_thresh + 1) | 0x8000_0000_0000_0000,
        ),
        ("thresh_hi_prev", hi_thresh - 1),
        ("thresh_hi", hi_thresh),
        ("thresh_hi_next", hi_thresh + 1),
        (
            "neg_thresh_hi_prev",
            (hi_thresh - 1) | 0x8000_0000_0000_0000,
        ),
        ("neg_thresh_hi", hi_thresh | 0x8000_0000_0000_0000),
        (
            "neg_thresh_hi_next",
            (hi_thresh + 1) | 0x8000_0000_0000_0000,
        ),
    ]
}

fn digest_f32_iter(iter: impl IntoIterator<Item = u32>) -> (usize, String) {
    let mut sha = Sha256::new();
    let mut line = String::with_capacity(128);
    let mut count = 0usize;
    for bits in iter {
        let v = f32::from_bits(bits);
        line.clear();
        let _ = writeln!(line, "{bits:08x}\t{v:?}\t{v}");
        sha.update(line.as_bytes());
        count += 1;
    }
    (count, sha.finish_hex())
}

fn digest_f64_iter(iter: impl IntoIterator<Item = u64>) -> (usize, String) {
    let mut sha = Sha256::new();
    let mut line = String::with_capacity(400);
    let mut count = 0usize;
    for bits in iter {
        let v = f64::from_bits(bits);
        line.clear();
        let _ = writeln!(line, "{bits:016x}\t{v:?}\t{v}");
        sha.update(line.as_bytes());
        count += 1;
    }
    (count, sha.finish_hex())
}

fn powers_of_two_f32() -> Vec<u32> {
    let mut out = Vec::with_capacity(2 * (23 + 254) * 3);
    for sign in [0u32, 0x8000_0000] {
        for shift in 0..23u32 {
            let base = 1u32 << shift;
            out.push(sign | (base - 1));
            out.push(sign | base);
            out.push(sign | (base + 1));
        }
        for exp in 1..=254u32 {
            let base = exp << 23;
            out.push(sign | (base - 1));
            out.push(sign | base);
            out.push(sign | (base + 1));
        }
    }
    out
}

fn powers_of_two_f64() -> Vec<u64> {
    let mut out = Vec::with_capacity(2 * (52 + 2046) * 3);
    for sign in [0u64, 0x8000_0000_0000_0000] {
        for shift in 0..52u32 {
            let base = 1u64 << shift;
            out.push(sign | (base - 1));
            out.push(sign | base);
            out.push(sign | (base + 1));
        }
        for exp in 1..=2046u64 {
            let base = exp << 52;
            out.push(sign | (base - 1));
            out.push(sign | base);
            out.push(sign | (base + 1));
        }
    }
    out
}

fn build_fixture_json() -> String {
    let (p32_count, p32_sha) = digest_f32_iter(powers_of_two_f32());
    let (p64_count, p64_sha) = digest_f64_iter(powers_of_two_f64());

    let mut s32 = F32_BULK_SEED;
    let (b32_count, b32_sha) =
        digest_f32_iter((0..BULK_COUNT).map(|_| splitmix64(&mut s32) as u32));
    let mut s64 = F64_BULK_SEED;
    let (b64_count, b64_sha) = digest_f64_iter((0..BULK_COUNT).map(|_| splitmix64(&mut s64)));

    let mut out = String::from("{\n  \"named_f32\": [\n");
    let n32 = named_f32_cases();
    for (i, (label, bits)) in n32.iter().enumerate() {
        let v = f32::from_bits(*bits);
        let comma = if i + 1 < n32.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\"label\": \"{label}\", \"bits\": \"0x{bits:08x}\", \"debug\": \"{v:?}\", \"display\": \"{v}\"}}{comma}"
        );
    }
    out.push_str("  ],\n  \"named_f64\": [\n");
    let n64 = named_f64_cases();
    for (i, (label, bits)) in n64.iter().enumerate() {
        let v = f64::from_bits(*bits);
        let comma = if i + 1 < n64.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\"label\": \"{label}\", \"bits\": \"0x{bits:016x}\", \"debug\": \"{v:?}\", \"display\": \"{v}\"}}{comma}"
        );
    }
    let _ = writeln!(
        out,
        "  ],\n  \"powers_of_two\": {{\n    \"f32\": {{\"count\": {p32_count}, \"sha256\": \"{p32_sha}\"}},\n    \"f64\": {{\"count\": {p64_count}, \"sha256\": \"{p64_sha}\"}}\n  }},\n  \"bulk\": {{\n    \"generator\": \"splitmix64\",\n    \"f32\": {{\"seed\": \"0x{F32_BULK_SEED:016x}\", \"count\": {b32_count}, \"sha256\": \"{b32_sha}\"}},\n    \"f64\": {{\"seed\": \"0x{F64_BULK_SEED:016x}\", \"count\": {b64_count}, \"sha256\": \"{b64_sha}\"}}\n  }}\n}}"
    );
    out
}

#[test]
fn sha256_matches_standard_vector() {
    let mut sha = Sha256::new();
    sha.update(b"abc");
    assert_eq!(
        sha.finish_hex(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn float_fixture_matches_compiler() {
    let fixture_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/float-fixture.json");
    let generated = build_fixture_json();
    if std::env::var_os("UPDATE_FLOAT_FIXTURE").is_some() {
        std::fs::write(&fixture_path, &generated).expect("write float-fixture.json");
        return;
    }
    let expected = std::fs::read_to_string(&fixture_path).expect("read float-fixture.json");
    assert_eq!(
        generated, expected,
        "tests/float-fixture.json differs from compiler output"
    );
}
