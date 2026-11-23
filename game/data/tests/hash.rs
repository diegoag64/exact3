//! The engine's hash against the published vectors of the function it is.
//!
//! [`Hasher`] is SipHash-1-3 under a fixed key. SipHash-c-d is one construction
//! for every count of rounds, so the same code is checked at 2-4 against the 64
//! vectors of the reference implementation, whose sixteenth is the worked example
//! of the paper that specifies it, and at 1-3 against the 64 vectors the Rust
//! standard library's tests hold for it. Vector `n` is the hash, under the key
//! `00 01 .. 0f`, of the `n` bytes `00 01 .. n-1`.

use exact_game_data::{Hasher, Sip};

const KEY: (u64, u64) = (0x0706_0504_0302_0100, 0x0f0e_0d0c_0b0a_0908);

#[rustfmt::skip]
const SIP_2_4: [u64; 64] = [
    0x726fdb47dd0e0e31, 0x74f839c593dc67fd, 0x0d6c8009d9a94f5a, 0x85676696d7fb7e2d,
    0xcf2794e0277187b7, 0x18765564cd99a68d, 0xcbc9466e58fee3ce, 0xab0200f58b01d137,
    0x93f5f5799a932462, 0x9e0082df0ba9e4b0, 0x7a5dbbc594ddb9f3, 0xf4b32f46226bada7,
    0x751e8fbc860ee5fb, 0x14ea5627c0843d90, 0xf723ca908e7af2ee, 0xa129ca6149be45e5,
    0x3f2acc7f57c29bdb, 0x699ae9f52cbe4794, 0x4bc1b3f0968dd39c, 0xbb6dc91da77961bd,
    0xbed65cf21aa2ee98, 0xd0f2cbb02e3b67c7, 0x93536795e3a33e88, 0xa80c038ccd5ccec8,
    0xb8ad50c6f649af94, 0xbce192de8a85b8ea, 0x17d835b85bbb15f3, 0x2f2e6163076bcfad,
    0xde4daaaca71dc9a5, 0xa6a2506687956571, 0xad87a3535c49ef28, 0x32d892fad841c342,
    0x7127512f72f27cce, 0xa7f32346f95978e3, 0x12e0b01abb051238, 0x15e034d40fa197ae,
    0x314dffbe0815a3b4, 0x027990f029623981, 0xcadcd4e59ef40c4d, 0x9abfd8766a33735c,
    0x0e3ea96b5304a7d0, 0xad0c42d6fc585992, 0x187306c89bc215a9, 0xd4a60abcf3792b95,
    0xf935451de4f21df2, 0xa9538f0419755787, 0xdb9acddff56ca510, 0xd06c98cd5c0975eb,
    0xe612a3cb9ecba951, 0xc766e62cfcadaf96, 0xee64435a9752fe72, 0xa192d576b245165a,
    0x0a8787bf8ecb74b2, 0x81b3e73d20b49b6f, 0x7fa8220ba3b2ecea, 0x245731c13ca42499,
    0xb78dbfaf3a8d83bd, 0xea1ad565322a1a0b, 0x60e61c23a3795013, 0x6606d7e446282b93,
    0x6ca4ecb15c5f91e1, 0x9f626da15c9625f3, 0xe51b38608ef25f57, 0x958a324ceb064572,
];

#[rustfmt::skip]
const SIP_1_3: [u64; 64] = [
    0xabac0158050fc4dc, 0xc9f49bf37d57ca93, 0x82cb9b024dc7d44d, 0x8bf80ab8e7ddf7fb,
    0xcf75576088d38328, 0xdef9d52f49533b67, 0xc50d2b50c59f22a7, 0xd3927d989bb11140,
    0x369095118d299a8e, 0x25a48eb36c063de4, 0x79de85ee92ff097f, 0x70c118c1f94dc352,
    0x78a384b157b4d9a2, 0x306f760c1229ffa7, 0x605aa111c0f95d34, 0xd320d86d2a519956,
    0xcc4fdd1a7d908b66, 0x9cf2689063dbd80c, 0x8ffc389cb473e63e, 0xf21f9de58d297d1c,
    0xc0dc2f46a6cce040, 0xb992abfe2b45f844, 0x7ffe7b9ba320872e, 0x525a0e7fdae6c123,
    0xf464aeb267349c8c, 0x45cd5928705b0979, 0x3a3e35e3ca9913a5, 0xa91dc74e4ade3b35,
    0xfb0bed02ef6cd00d, 0x88d93cb44ab1e1f4, 0x540f11d643c5e663, 0x2370dd1f8c21d1bc,
    0x81157b6c16a7b60d, 0x4d54b9e57a8ff9bf, 0x759f12781f2a753e, 0xcea1a3bebf186b91,
    0x2cf508d3ada26206, 0xb6101c2da3c33057, 0xb3f47496ae3a36a1, 0x626b57547b108392,
    0xc1d2363299e41531, 0x667cc1923f1ad944, 0x65704ffec8138825, 0x24f280d1c28949a6,
    0xc2ca1cedfaf8876b, 0xc2164bfc9f042196, 0xa16e9c9368b1d623, 0x49fb169c8b5114fd,
    0x9f3143f8df074c46, 0xc6fdaf2412cc86b3, 0x7eaf49d10a52098f, 0x1cf313559d292f9a,
    0xc44a30dda2f41f12, 0x36fae98943a71ed0, 0x318fb34c73f0bce6, 0xa27abf3670a7e980,
    0xb4bcc0db243c6d75, 0x23f8d852fdb71513, 0x8f035f4da67d8a08, 0xd89cd0e5b7e8f148,
    0xf6f4e6bcf7a644ee, 0xaec59ad80f1837f2, 0xc3b2f6154b6694e0, 0x9d199062b7bbb3a8,
];

/// Checks SipHash-`C`-`D` against 64 vectors: each message written whole, and
/// written in two parts split at every place, which is every way a write can end
/// inside a word.
fn agrees<const C: usize, const D: usize>(vectors: &[u64; 64]) -> Result<(), String> {
    let message: Vec<u8> = (0..64).collect();
    for (len, vector) in vectors.iter().enumerate() {
        let mut whole = Sip::<C, D>::keyed(KEY.0, KEY.1);
        whole.raw(&message[..len]);
        if whole.finish() != *vector {
            return Err(format!(
                "the message of {len} bytes hashes to {:#018x}, and its vector is {vector:#018x}",
                whole.finish()
            ));
        }
        for split in 0..=len {
            let mut parts = Sip::<C, D>::keyed(KEY.0, KEY.1);
            parts.raw(&message[..split]);
            parts.raw(&message[split..len]);
            if parts.finish() != *vector {
                return Err(format!("{len} bytes split at {split} hash otherwise"));
            }
        }
    }
    Ok(())
}

#[test]
fn siphash_2_4_agrees_with_the_reference_vectors() {
    assert_eq!(SIP_2_4[15], 0xa129_ca61_49be_45e5, "the paper's example");
    agrees::<2, 4>(&SIP_2_4).unwrap();
}

#[test]
fn siphash_1_3_agrees_with_its_published_vectors() {
    agrees::<1, 3>(&SIP_1_3).unwrap();
}

#[test]
fn seeded_another_count_of_rounds_is_refused_by_the_vectors() {
    let seeded = [
        agrees::<2, 4>(&SIP_1_3),
        agrees::<1, 3>(&SIP_2_4),
        agrees::<1, 2>(&SIP_1_3),
        agrees::<0, 3>(&SIP_1_3),
    ];
    for refused in seeded {
        let refused = refused.expect_err("another function agreed with the vectors");
        assert!(
            refused.contains("the message of 0 bytes hashes to"),
            "{refused}"
        );
    }
}

/// A fixed stream of bytes that is not the vectors' own.
fn noise(len: usize) -> Vec<u8> {
    let mut x = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 32) as u8
    };
    (0..len).map(|_| next()).collect()
}

#[test]
#[allow(deprecated)]
fn siphash_2_4_agrees_with_the_standard_librarys_under_other_keys_and_lengths() {
    use std::hash::{Hasher as _, SipHasher};
    let bytes = noise(600);
    for len in 0..300 {
        let (k0, k1) = (
            0x9e37_79b9_7f4a_7c15u64.wrapping_mul(len as u64),
            !(len as u64) << 17,
        );
        let (mut ours, mut theirs) = (Sip::<2, 4>::keyed(k0, k1), SipHasher::new_with_keys(k0, k1));
        ours.raw(&bytes[len..2 * len]);
        theirs.write(&bytes[len..2 * len]);
        assert_eq!(ours.finish(), theirs.finish(), "{len} bytes");
    }
}

#[test]
fn words_lengths_and_strings_are_the_bytes_they_stand_for() {
    let bytes = noise(40);
    for before in 0..=8 {
        let (mut words, mut raw) = (Hasher::new(), Hasher::new());
        words.raw(&bytes[..before]);
        raw.raw(&bytes[..before]);
        // A word is its eight little-endian bytes, wherever the stream stands.
        words.u64(0x0102_0304_0506_0708);
        raw.raw(&[8, 7, 6, 5, 4, 3, 2, 1]);
        // Bytes are their length as a word, then themselves; a string is its bytes.
        words.bytes(&bytes[before..]);
        raw.raw(&((bytes.len() - before) as u64).to_le_bytes());
        raw.raw(&bytes[before..]);
        words.str("a name");
        raw.raw(&6u64.to_le_bytes());
        raw.raw(b"a name");
        assert_eq!(words, raw, "after {before} bytes");
        assert_eq!(words.finish(), raw.finish());
    }
}

#[test]
fn the_engines_hash_is_siphash_1_3_under_its_key() {
    let key = |half: &[u8; 8]| u64::from_le_bytes(*half);
    let named = Sip::<1, 3>::keyed(key(b"exact.ga"), key(b"me.hash1"));
    assert_eq!(Hasher::new(), named);
    assert_eq!(Hasher::default(), named);
    // What it gives for no bytes, and for one word: a change of the function or
    // of its key changes every hash the engine has pinned.
    let mut word = Hasher::new();
    word.u64(1);
    assert_eq!(
        (Hasher::new().finish(), word.finish()),
        (0x593d_86ad_4c92_12a1, 0x3b8d_a439_5d5c_264e)
    );
}
