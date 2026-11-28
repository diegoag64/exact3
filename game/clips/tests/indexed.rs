#[path = "common/indexed.rs"]
mod fixture;
use exact_game_asset::animation::AnimatedModel;
use exact_game_clips::{
    Blending, ClipId, Cursor, Fading, Library, Mode, Playing, Sampled, Space, SpaceId, ONE,
};
use exact_game_clips_indexed::{sample_joints, sample_nodes, InPlay};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::{Curve, Tick};

fn judge(model: AnimatedModel<'_>, sampled: Sampled<'_>, count: usize) {
    let entries: Vec<_> = sampled
        .entries_fixed()
        .map(|(clip, pos, weight)| {
            let curve = (0..model.clip_count())
                .map(|i| model.clip(i).unwrap())
                .find(|c| c.id == clip.id().0)
                .unwrap();
            InPlay::paired(curve, clip.id().0, clip.length(), pos, weight).unwrap()
        })
        .collect();
    let mut poses = vec![Pose::IDENTITY; count];
    sample_nodes(model, &entries, 0, &mut poses).unwrap();
    for (node, pose) in poses.iter().enumerate() {
        let expected = Pose {
            translation: sampled.get::<Vec3>(&format!("n{node}t0")).unwrap(),
            rotation: sampled.get::<Quat>(&format!("n{node}t1")).unwrap(),
            scale: sampled.get::<Vec3>(&format!("n{node}t2")).unwrap(),
        };
        assert_eq!(pose_bits(*pose), pose_bits(expected));
    }
    let mut joints = vec![Pose::IDENTITY; model.joint_count() as usize];
    sample_joints(model, &entries, 0, &mut joints).unwrap();
    judge_joints(model, sampled, 0, &joints);
}
fn judge_joints(model: AnimatedModel<'_>, sampled: Sampled<'_>, first: u32, poses: &[Pose]) {
    for (i, pose) in poses.iter().enumerate() {
        let node = model.joint(first + i as u32).unwrap().node;
        let expected = Pose {
            translation: sampled.get::<Vec3>(&format!("n{node}t0")).unwrap(),
            rotation: sampled.get::<Quat>(&format!("n{node}t1")).unwrap(),
            scale: sampled.get::<Vec3>(&format!("n{node}t2")).unwrap(),
        };
        assert_eq!(pose_bits(*pose), pose_bits(expected));
    }
}
fn pose_bits(p: Pose) -> [u32; 10] {
    [
        p.translation.x,
        p.translation.y,
        p.translation.z,
        p.rotation.x,
        p.rotation.y,
        p.rotation.z,
        p.rotation.w,
        p.scale.x,
        p.scale.y,
        p.scale.z,
    ]
    .map(f32::to_bits)
}
fn agreement(count: usize) {
    for interpolation in 0..3 {
        let (bytes, clips) = fixture::make(count, interpolation);
        let model = AnimatedModel::read(&bytes).unwrap();
        let space = Space::plane(
            "mix",
            &[
                ([0.0, 0.0], ClipId::of("one")),
                ([1.0, 0.0], ClipId::of("two")),
                ([0.0, 1.0], ClipId::of("three")),
            ],
            &[[0, 1, 2]],
        );
        let lib = Library::new(clips, vec![space]).unwrap();
        for tick in [0, 1, 2, 5, 9, 12, 13, 25] {
            for phase in [0.0, 0.5] {
                for mode in [Mode::Once, Mode::Loop, Mode::PingPong] {
                    let mut cursor = Cursor::new(Tick(0));
                    cursor.mode = mode;
                    for rate in [ONE, -ONE] {
                        cursor.rate = rate;
                        judge(
                            model,
                            cursor.sample(lib.clip(ClipId::of("one")), Tick(tick), phase),
                            count,
                        );
                    }
                    let mut from = Playing::new(ClipId::of("one"), mode);
                    let mut to = Playing::new(ClipId::of("two"), mode);
                    let mut crossed = Vec::new();
                    for _ in 0..tick {
                        from.step(&lib, &mut crossed);
                        to.step(&lib, &mut crossed);
                    }
                    let fade = Fading {
                        from,
                        elapsed: 2,
                        ticks: 5,
                        ease: Curve::Linear,
                    };
                    judge(model, fade.sample(&lib, &to, phase), count);
                }
                for param in [[0.0, 0.0], [0.4, 0.0], [0.3, 0.4]] {
                    let mut blend = Blending::new(SpaceId::of("mix"), param);
                    for _ in 0..tick {
                        blend.step(&lib, &mut Vec::new());
                    }
                    judge(model, blend.sample(&lib, phase), count);
                }
            }
        }
    }
}
#[test]
fn generated_local_curves_agree_bit_for_bit_in_every_mode_and_blend() {
    agreement(1);
}
#[test]
#[ignore = "the wide generated interpolation law runs hourly"]
fn wide_generated_agreement() {
    agreement(8);
}

#[test]
#[cfg(debug_assertions)]
fn work_is_bounded_by_requested_joints_and_a_full_rescan_seed_is_refused() {
    let (bytes, _) = fixture::make(64, 1);
    let model = AnimatedModel::read(&bytes).unwrap();
    let entries = [InPlay {
        clip: model.clip(0).unwrap(),
        position: 32768,
        weight: 1.0,
    }];
    let mut output = [Pose::IDENTITY; 64];
    for characters in [8u64, 64] {
        let mut keys = 0;
        let mut nodes = 0;
        let mut curves = 0;
        for _ in 0..characters {
            let work = sample_nodes(model, &entries, 0, &mut output).unwrap();
            keys += work.keys;
            nodes += work.nodes;
            curves += work.curves;
        }
        let bound = characters * 64 * 3 * 5;
        let judge = |visits| visits <= bound;
        assert!(judge(keys));
        let mut excess = 0;
        for _ in 0..characters {
            for _ in 0..2 {
                excess += sample_nodes(model, &entries, 0, &mut output).unwrap().keys;
            }
        }
        assert!(!judge(excess));
        assert_eq!(nodes, characters * 64);
        assert_eq!(curves, characters * 64 * 3);
        println!("characters={characters} nodes={nodes} curves={curves} keys={keys} bound={bound}; rescan seed refused");
    }
    let work = sample_nodes(model, &entries, 63, &mut output[..1]).unwrap();
    assert_eq!(work.nodes, 1);
    assert!(work.keys <= 15);
}

#[test]
#[ignore = "the curve throughput measurement runs hourly"]
fn measure_indexed_curves() {
    let (bytes, _) = fixture::make(64, 1);
    let model = AnimatedModel::read(&bytes).unwrap();
    let mut output = [Pose::IDENTITY; 64];
    let start = std::time::Instant::now();
    let frames = 240;
    for frame in 0..frames {
        let entry = [InPlay {
            clip: model.clip(0).unwrap(),
            position: (frame % 720) as u64 * 1024,
            weight: 1.0,
        }];
        for _ in 0..64 {
            sample_nodes(model, &entry, 0, std::hint::black_box(&mut output)).unwrap();
        }
    }
    println!(
        "indexed 64x64x3 curves: {} us/frame",
        start.elapsed().as_micros() as f64 / f64::from(frames)
    );
}

#[test]
#[cfg(debug_assertions)]
fn a_changed_curve_is_refused_by_the_named_comparison() {
    let (bytes, clips) = fixture::make(1, 1);
    let model = AnimatedModel::read(&bytes).unwrap();
    judge(model, exact_game_clips::sample(&clips[0], 0, 0.5), 1);
    let mut changed = bytes.clone();
    let geometry = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let keys = 40 + geometry + 56 + 56 + 3 * 24 + 8 + 3 * 24;
    changed[keys + 8..keys + 12].copy_from_slice(&2.0f32.to_le_bytes());
    let wrong = AnimatedModel::read(&changed).unwrap();
    assert_eq!(wrong.clip(0).unwrap().id, model.clip(0).unwrap().id);
    assert!(std::panic::catch_unwind(|| {
        judge(wrong, exact_game_clips::sample(&clips[0], 0, 0.5), 1);
    })
    .is_err());
}

#[test]
fn joint_sampling_uses_node_indices_including_a_shared_node() {
    let (bytes, clips) = fixture::make_with_joints(4, 1, &[1, 1, 3]);
    let model = AnimatedModel::read(&bytes).unwrap();
    let sampled = exact_game_clips::sample(&clips[0], 0, 0.5);
    judge(model, sampled, 4);
    let entries = [InPlay {
        clip: model.clip(0).unwrap(),
        position: 32768,
        weight: 1.0,
    }];
    let mut output = [Pose::IDENTITY; 2];
    sample_joints(model, &entries, 1, &mut output).unwrap();
    judge_joints(model, sampled, 1, &output);
    #[cfg(debug_assertions)]
    {
        sample_nodes(model, &entries, 1, &mut output).unwrap();
        assert!(std::panic::catch_unwind(|| judge_joints(model, sampled, 1, &output)).is_err());
    }
}
