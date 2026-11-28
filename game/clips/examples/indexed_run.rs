//! A borrowed model and a frame loop, with no library or owned clip construction.
use exact_game_asset::animation::AnimatedModel;
use exact_game_clips_indexed::{sample_nodes, InPlay};
use exact_game_core::math::Pose;

const TEXT: &str = include_str!("../tests/fixtures/indexed.hex");
const SIZE: usize = 35955;
const fn bytes() -> [u8; SIZE] {
    let text = TEXT.as_bytes();
    let mut out = [0; SIZE];
    let mut at = 0;
    let mut digit = 0;
    while at < text.len() {
        let v = match text[at] {
            b'0'..=b'9' => text[at] - b'0',
            b'a'..=b'f' => text[at] - b'a' + 10,
            _ => {
                at += 1;
                continue;
            }
        };
        out[digit / 2] = (out[digit / 2] << 4) | v;
        digit += 1;
        at += 1;
    }
    assert!(digit == SIZE * 2);
    out
}
static RECORD: [u8; SIZE] = bytes();

/// The refusal sentinel is `u64::MAX`; rebake the fixture if it is returned.
pub fn run(frames: u32, characters: u32, blended: u32) -> u64 {
    let Ok(model) = AnimatedModel::read(&RECORD) else {
        return u64::MAX;
    };
    let Some(clip) = model.clip(0) else {
        return u64::MAX;
    };
    let mut poses = [Pose::IDENTITY; 64];
    let mut digest = 0u64;
    for frame in 0..frames.min(65535) {
        let entries = [
            InPlay {
                clip,
                position: u64::from(frame % 120) * 1024,
                weight: 0.5,
            },
            InPlay {
                clip,
                position: 65536,
                weight: 0.3,
            },
            InPlay {
                clip,
                position: 98304,
                weight: 0.2,
            },
        ];
        for _ in 0..characters.min(64) {
            let entries = &entries[..if blended == 0 { 1 } else { 3 }];
            if sample_nodes(
                model,
                std::hint::black_box(entries),
                0,
                std::hint::black_box(&mut poses),
            )
            .is_err()
            {
                return u64::MAX;
            }
            for pose in &poses {
                digest = digest.wrapping_add(u64::from(pose.rotation.z.to_bits()));
            }
        }
    }
    digest
}

fn main() {
    println!("{:016x}", run(120, 64, 1));
    let start = std::time::Instant::now();
    let digest = run(240, 64, 0);
    println!(
        "64x64x3 curves: {} us/frame; digest={digest:016x}",
        start.elapsed().as_micros() as f64 / 240.0
    );
}
