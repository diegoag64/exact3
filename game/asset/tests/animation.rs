use exact_game_asset::animation::{self, AnimatedModel, Animation, Motion};
#[cfg(debug_assertions)]
use exact_game_asset::Refused;

#[cfg(debug_assertions)]
#[path = "common/motion_counts.rs"]
mod motion_counts;

#[test]
#[cfg(debug_assertions)]
fn hostile_curve_counts_refuse_without_wrapping() {
    assert_eq!(motion_counts::refusals(), 3);
}

fn fixture() -> Vec<u8> {
    let text = include_str!("../../clips/tests/fixtures/indexed.hex");
    text.split_whitespace()
        .flat_map(|line| {
            (0..line.len())
                .step_by(2)
                .map(move |i| u8::from_str_radix(&line[i..i + 2], 16).unwrap())
        })
        .collect()
}
#[test]
fn motion_sections_round_trip_without_changing_their_bytes() {
    let bytes = fixture();
    let r = AnimatedModel::read(&bytes).unwrap();
    let nodes: Vec<_> = (0..r.node_count()).map(|i| r.node(i).unwrap()).collect();
    let joints: Vec<_> = (0..r.joint_count()).map(|i| r.joint(i).unwrap()).collect();
    let clip = r.clip(0).unwrap();
    let curves: Vec<Vec<_>> = (0..r.node_count())
        .flat_map(|n| {
            (0..3).map(move |t| {
                let c = clip.curve(n, t).unwrap();
                (0..c.len()).map(|k| c.key(k).unwrap()).collect()
            })
        })
        .collect();
    let n = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let geometry = &bytes[40..40 + n];
    let again = animation::write(
        geometry,
        Motion {
            nodes: &nodes,
            joints: &joints,
            clips: &[Animation {
                name: clip.name,
                length: clip.length,
                curves: &curves,
            }],
            bindings: &[r.binding(0).unwrap()],
            weights: &[],
        },
    )
    .unwrap();
    assert_eq!(bytes, again);
    let rigid = AnimatedModel::read(geometry).unwrap();
    assert_eq!(rigid.clip_count(), 0);
    assert_eq!(rigid.joint_count(), 0);
}
#[test]
#[cfg(debug_assertions)]
fn malformed_motion_fields_are_refused_before_sampling() {
    let bytes = fixture();
    let geometry = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let node = 40 + geometry;
    let joint = node + 64 * 56;
    let clip = joint + 64 * 56;
    let curve = clip + 24 + 8;
    let key = curve + 64 * 24;
    for (at, value, code) in [
        (36, 1, Refused::Field),
        (node, 0, Refused::Order),
        (joint, 64, Refused::Order),
        (clip + 20, 1, Refused::Field),
        (curve, 1, Refused::Order),
        (key + 8, f32::NAN.to_bits(), Refused::Field),
        (key + 56, 0, Refused::Order),
    ] {
        let mut changed = bytes.clone();
        changed[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert_eq!(
            AnimatedModel::read(&changed).unwrap_err(),
            code,
            "offset {at}"
        );
    }
    for end in [0, 5, 39, 40, node, clip, bytes.len() - 1] {
        assert!(AnimatedModel::read(&bytes[..end]).is_err());
    }
    let mut changed = bytes;
    changed[16..20].copy_from_slice(&257u32.to_le_bytes());
    assert_eq!(AnimatedModel::read(&changed).unwrap_err(), Refused::Bound);
}

#[test]
#[cfg(debug_assertions)]
fn finite_inputs_that_overflow_a_palette_are_refused() {
    use exact_game_asset::skeleton::{compose, Matrix};
    use exact_game_core::math::{Pose, Vec3};
    let mut bytes = fixture();
    let geometry = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let bind = 40 + geometry + 64 * 56 + 8;
    bytes[bind..bind + 4].copy_from_slice(&2.0f32.to_le_bytes());
    let model = AnimatedModel::read(&bytes).unwrap();
    let mut poses = [Pose::IDENTITY; 64];
    let mut worlds = [Matrix::IDENTITY; 64];
    let mut palette = worlds;
    compose(model, &poses, &mut worlds, &mut palette).unwrap();
    poses[0].scale = Vec3::new(f32::MAX, 1.0, 1.0);
    assert_eq!(
        compose(model, &poses, &mut worlds, &mut palette),
        Err(Refused::Field)
    );
}
