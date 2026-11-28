#![allow(dead_code)]

pub fn word(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

pub fn triangle() -> Vec<u8> {
    let mut bytes = vec![0; 384];
    bytes[..6].copy_from_slice(b"EXAR\x05\x01");
    for (at, value) in [(8, 3), (12, 3), (16, 1), (20, 1), (24, 1)] {
        word(&mut bytes, at, value);
    }
    for (i, p) in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        .iter()
        .enumerate()
    {
        let at = 40 + i * 36;
        for (j, f) in p.iter().enumerate() {
            word(&mut bytes, at + j * 4, f.to_bits());
        }
        word(&mut bytes, at + 20, 1.0f32.to_bits());
        word(&mut bytes, at + 24, u32::MAX);
        word(&mut bytes, 148 + i * 4, i as u32);
    }
    for (at, value) in [
        (164, 3),
        (172, 3),
        (196, 1.0f32.to_bits()),
        (200, 1.0f32.to_bits()),
    ] {
        word(&mut bytes, at, value);
    }
    for at in [208, 212, 216, 220, 236, 240] {
        word(&mut bytes, at, 1.0f32.to_bits());
    }
    for slot in 0..5 {
        word(&mut bytes, 256 + slot * 8, u32::MAX);
    }
    word(&mut bytes, 312, u32::MAX);
    for i in 0..4 {
        word(&mut bytes, 320 + i * 20, 1.0f32.to_bits());
    }
    bytes
}

pub fn verdicts() -> u64 {
    use exact_game_asset::animation::AnimatedModel;
    use exact_game_asset::model::ModelRecord;
    use exact_game_core::data::Hasher;
    let bytes = triangle();
    let mut h = Hasher::new();
    h.bytes(ModelRecord::read(&bytes).unwrap().vertices());
    for end in 0..bytes.len() {
        h.bytes(
            ModelRecord::read(&bytes[..end])
                .unwrap_err()
                .code()
                .as_bytes(),
        );
    }
    for (at, value) in [
        (8, u32::MAX),
        (148, 3),
        (164, 4),
        (172, 2),
        (176, 1),
        (196, 0),
        (40, f32::NAN.to_bits()),
        (60, 0),
        (256, 0),
        (248, 3),
        (312, 0),
    ] {
        let mut bad = bytes.clone();
        word(&mut bad, at, value);
        h.bytes(ModelRecord::read(&bad).unwrap_err().code().as_bytes());
    }
    let mut moving = animated_triangle();
    h.bytes(AnimatedModel::read(&moving).unwrap().geometry.vertices());
    let joint = 40 + bytes.len() + 56;
    word(&mut moving, joint, 1);
    let code = AnimatedModel::read(&moving).unwrap_err();
    assert_eq!(code, exact_game_asset::Refused::Order);
    h.bytes(code.code().as_bytes());
    h.finish()
}

pub fn animated_triangle() -> Vec<u8> {
    use exact_game_asset::animation::{self, Binding, Joint, Motion, RigNode};
    use exact_game_asset::model::NONE;
    use exact_game_asset::skeleton::Matrix;
    use exact_game_core::math::Pose;
    animation::write(
        &triangle(),
        Motion {
            nodes: &[RigNode {
                parent: NONE,
                source: 0,
                name: "root",
                rest: Pose::IDENTITY,
            }],
            joints: &[Joint {
                node: 0,
                parent: NONE,
                inverse_bind: Matrix::IDENTITY,
            }],
            clips: &[],
            bindings: &[Binding {
                node: 0,
                weights: NONE,
            }],
            weights: &[],
        },
    )
    .unwrap()
}
