//! The WAV decoder: integer PCM at 8, 16, 24 and 32 bits and 32-bit float, one
//! channel or two, to sixteen bits rounded to nearest; a hostile file refused
//! with a sentence.

mod common;

use common::encode::wav;
use exact_game_asset_bake::wav::{decode, Sound};

/// Each format's bytes for the values -1, -0.5, 0, a small step and nearly 1,
/// and the sixteen-bit samples they decode to.
fn formats() -> Vec<(u16, u16, Vec<u8>, Vec<i16>)> {
    let ints = |bits: u32, values: &[i64]| -> Vec<u8> {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes()[..bits as usize / 8].to_vec())
            .collect()
    };
    vec![
        (
            1,
            8,
            vec![0, 64, 128, 129, 255],
            vec![-32_768, -16_384, 0, 256, 32_512],
        ),
        (
            1,
            16,
            ints(16, &[-32_768, -16_384, 0, 1, 32_767]),
            vec![-32_768, -16_384, 0, 1, 32_767],
        ),
        (
            1,
            24,
            ints(24, &[-8_388_608, -4_194_304, 0, 128, 8_388_607]),
            vec![-32_768, -16_384, 0, 1, 32_767],
        ),
        (
            1,
            32,
            ints(
                32,
                &[i32::MIN.into(), -(1 << 30), 0, 1 << 15, i32::MAX.into()],
            ),
            vec![-32_768, -16_384, 0, 1, 32_767],
        ),
        (
            3,
            32,
            [-1.0f32, -0.5, 0.0, 1.0 / 32_767.0, 2.0]
                .iter()
                .flat_map(|f| f.to_le_bytes())
                .collect(),
            vec![-32_767, -16_384, 0, 1, 32_767],
        ),
    ]
}

#[test]
fn every_format_decodes_to_sixteen_bits() {
    for (format, bits, data, samples) in formats() {
        let got = decode(&wav(format, 1, 22_050, bits, &data));
        assert_eq!(
            got,
            Ok(Sound {
                rate: 22_050,
                channels: 1,
                samples
            }),
            "format {format} at {bits}"
        );
    }
    let stereo = decode(&wav(1, 2, 48_000, 16, &[1, 0, 2, 0, 3, 0, 4, 0]));
    assert_eq!(
        stereo,
        Ok(Sound {
            rate: 48_000,
            channels: 2,
            samples: vec![1, 2, 3, 4]
        })
    );
}

#[test]
fn every_hostile_file_is_refused_with_a_sentence() {
    let good = wav(1, 1, 8_000, 16, &[0; 8]);
    let mut lies = good.clone();
    lies[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    let cases = [
        ("not RIFF", b"RIFX0000WAVE".to_vec(), "not a WAV file"),
        ("a length that lies", lies, "runs past the end"),
        (
            "truncated",
            good[..good.len() - 3].to_vec(),
            "runs past the end",
        ),
        (
            "three channels",
            wav(1, 3, 8_000, 16, &[0; 6]),
            "3 channels",
        ),
        ("twelve bits", wav(1, 1, 8_000, 12, &[0; 6]), "at 12 bits"),
        ("zero rate", wav(1, 1, 0, 16, &[0; 2]), "zero rate"),
        ("no data", wav(1, 1, 8_000, 16, &[]), "empty"),
        (
            "half a frame",
            wav(1, 2, 8_000, 16, &[0; 6]),
            "not whole frames",
        ),
        (
            "no format",
            b"RIFF\x04\0\0\0WAVE".to_vec(),
            "no format chunk",
        ),
    ];
    for (name, file, sentence) in cases {
        match std::panic::catch_unwind(|| decode(&file)) {
            Ok(Err(why)) => assert!(why.contains(sentence), "{name}: {why}"),
            other => panic!("{name}: {other:?}"),
        }
    }
}
