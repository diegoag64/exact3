//! The palette's three stages, over 64 characters of 64 entries.
use exact_game_asset::animation::AnimatedModel;
use exact_game_asset::skeleton::{compose, Matrix};
use exact_game_clips_indexed::{sample_nodes, InPlay};
use exact_game_core::math::Pose;
use exact_gpu_device::{ByteRange, Command, Handle};
use std::hint::black_box;
#[path = "../../src/palette_bytes.rs"]
mod bytes;

pub fn run(stage: u32, frames: u32) -> u32 {
    assert!(stage < 3);
    let text = include_str!("../crowd.hex");
    let record: Vec<_> = text
        .split_whitespace()
        .flat_map(|line| {
            (0..line.len())
                .step_by(2)
                .map(move |i| u8::from_str_radix(&line[i..i + 2], 16).unwrap())
        })
        .collect();
    let model = AnimatedModel::read(&record).unwrap();
    assert_eq!(model.node_count(), 64);
    assert_eq!(model.joint_count(), 64);
    let mut poses = vec![Pose::IDENTITY; 64 * 64];
    let mut rows = vec![Matrix::IDENTITY; 64 * 128];
    let mut entries = [InPlay {
        clip: model.clip(0).unwrap(),
        position: 32768,
        weight: 1.0,
    }];
    for i in 0..64 {
        sample_nodes(model, &entries, 0, &mut poses[i * 64..(i + 1) * 64]).unwrap();
        let (worlds, palette) = rows[i * 128..(i + 1) * 128].split_at_mut(64);
        compose(model, &poses[i * 64..(i + 1) * 64], worlds, palette).unwrap();
    }
    let mut device_rows = vec![0; 64 * 64 * 48];
    let mut check = 0u32;
    for n in 0..frames {
        match stage {
            0 => {
                entries[0].position = u64::from(n % 65536);
                for poses in poses.chunks_exact_mut(64) {
                    sample_nodes(black_box(model), &entries, 0, black_box(poses)).unwrap();
                }
                check = check.wrapping_add(
                    black_box(&poses)[n as usize % poses.len()]
                        .rotation
                        .w
                        .to_bits(),
                );
            }
            1 => {
                for (poses, rows) in poses.chunks_exact(64).zip(rows.chunks_exact_mut(128)) {
                    let (worlds, palette) = rows.split_at_mut(64);
                    compose(black_box(model), black_box(poses), worlds, palette).unwrap();
                }
                check =
                    check.wrapping_add(black_box(&rows)[n as usize % rows.len()].0[0][0].to_bits());
            }
            2 => {
                for (i, rows) in rows.chunks_exact(128).enumerate() {
                    bytes::encode_into(
                        black_box(rows[64..].iter()),
                        &mut device_rows[i * 64 * 48..(i + 1) * 64 * 48],
                    );
                }
                let mut staged = Vec::with_capacity(device_rows.len());
                staged.extend_from_slice(&device_rows);
                let commands = vec![Command::WriteBuffer {
                    buffer: Handle::new(0, 1),
                    offset: 0,
                    bytes: ByteRange {
                        offset: 0,
                        length: staged.len() as u32,
                    },
                }];
                check = check.wrapping_add(staged.len() as u32);
                black_box((commands, staged));
            }
            _ => unreachable!(),
        }
    }
    check
}
