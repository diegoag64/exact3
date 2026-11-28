use exact_game_asset::animation::AnimatedModel;
use exact_game_asset::skeleton::{compose, Matrix};
use exact_game_asset_bake::gltf;
use exact_game_clips_indexed::{sample_nodes, InPlay};
use exact_game_core::math::{Pose, Vec3};

const ARM: &[u8] = include_bytes!("models/arm.gltf");

fn palette(bytes: &[u8], phase: u64) -> (Vec<Matrix>, Vec<Matrix>) {
    let r = AnimatedModel::read(bytes).unwrap();
    let mut poses = vec![Pose::IDENTITY; r.node_count() as usize];
    let entries = [InPlay {
        clip: r.clip(0).unwrap(),
        position: phase,
        weight: 1.0,
    }];
    sample_nodes(r, &entries, 0, &mut poses).unwrap();
    let mut worlds = vec![Matrix::IDENTITY; poses.len()];
    let mut palette = vec![Matrix::IDENTITY; r.joint_count() as usize];
    compose(r, &poses, &mut worlds, &mut palette).unwrap();
    (worlds, palette)
}

#[test]
fn the_hand_authored_arm_bakes_reads_samples_and_composes() {
    let baked = gltf::bake_at(ARM, "arm.gltf", 1).unwrap();
    assert_eq!(baked.record[5], 2);
    let r = AnimatedModel::read(&baked.record).unwrap();
    assert_eq!(r.joint_count(), 2);
    assert_eq!(r.node(0).unwrap().name, "shoulder");
    assert_eq!(r.node(1).unwrap().parent, 0);
    assert_eq!(r.node(1).unwrap().rest.translation, Vec3::X);
    assert_eq!(r.weights(2).unwrap().weights, [0.5, 0.5, 0.0, 0.0]);
    let (half, _) = palette(&baked.record, 32768);
    let wrist = half[1].point(Vec3::ZERO);
    assert!((wrist.length() - 1.0).abs() < 1e-6);
    assert!((wrist.x - core::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    let (_, rest) = palette(&baked.record, 0);
    for matrix in rest {
        assert_eq!(matrix, Matrix::IDENTITY);
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_composed_interpolation_is_refused_by_the_length_judge() {
    let baked = gltf::bake_at(ARM, "arm.gltf", 1).unwrap();
    let (start, _) = palette(&baked.record, 0);
    let (end, _) = palette(&baked.record, 65536);
    let chord = (start[1].point(Vec3::ZERO) + end[1].point(Vec3::ZERO)) * 0.5;
    let judge = |v: Vec3| (v.length() - 1.0).abs() < 1e-6;
    assert!(!judge(chord));
    assert!(judge(palette(&baked.record, 32768).0[1].point(Vec3::ZERO)));
}

mod models;
#[path = "models/skin.rs"]
mod skin;

#[test]
fn root_motion_and_markers_are_simulation_content_and_the_record_holds_rest() {
    let b = gltf::bake_at(&skin::translation(0, true), "root.glb", 1).unwrap();
    let r = AnimatedModel::read(&b.record).unwrap();
    let clip = &b.clips[0];
    assert_eq!(clip.name(), r.clip(0).unwrap().name);
    assert_eq!(clip.length(), r.clip(0).unwrap().length);
    assert_eq!(clip.markers()[0].tick, 1);
    assert!(r.clip(0).unwrap().curve(0, 0).unwrap().is_empty());
    let motion = exact_game_clips::sample(clip, 0, 0.5)
        .get::<Vec3>("root")
        .unwrap();
    let still = palette(&b.record, 32768).0[0].point(Vec3::ZERO);
    assert_eq!(still, Vec3::ZERO);
    assert_eq!(still + motion, Vec3::X);
    assert_eq!(clip.id().0, r.clip(0).unwrap().id);
    #[cfg(debug_assertions)]
    assert!(InPlay::paired(r.clip(0).unwrap(), clip.id().0, 2, 0, 1.0).is_err());
}

#[test]
fn a_vertex_weighted_to_two_different_joints_lands_on_the_blend() {
    let b = gltf::bake_at(&skin::translation(1, false), "blend.glb", 1).unwrap();
    let p = palette(&b.record, 65536).1;
    let v = Vec3::new(0.0, 1.0, 0.0);
    assert_eq!(p[0].point(v), v);
    assert_eq!(p[1].point(v), Vec3::new(2.0, 1.0, 0.0));
    assert_eq!(
        p[0].point(v) * 0.5 + p[1].point(v) * 0.5,
        Vec3::new(1.0, 1.0, 0.0)
    );
}

#[test]
fn nonuniform_rest_scale_and_inverse_bind_survive_the_record() {
    let (json, mut bin) = skin::source();
    let json = json.replace(
        "\"name\": \"shoulder\"",
        "\"name\": \"shoulder\", \"scale\": [2,3,4]",
    );
    for joint in 0..2 {
        for (offset, value) in [(0, 0.5), (20, 1.0 / 3.0), (40, 0.25)] {
            skin::f32_at(&mut bin, 140 + joint * 64 + offset, value);
        }
    }
    let b = gltf::bake_at(&models::glb(&json, bin), "scale.glb", 1).unwrap();
    let r = AnimatedModel::read(&b.record).unwrap();
    assert_eq!(r.node(0).unwrap().rest.scale, Vec3::new(2.0, 3.0, 4.0));
    let (_, p) = palette(&b.record, 0);
    for matrix in p {
        assert_eq!(matrix, Matrix::IDENTITY);
    }
    let half = palette(&b.record, 32768).0;
    assert!((half[1].point(Vec3::ZERO).length() - 2.0).abs() < 1e-6);
    #[cfg(debug_assertions)]
    {
        let mut poses = [Pose::IDENTITY; 3];
        sample_nodes(r, &[], 0, &mut poses).unwrap();
        poses[0].scale = Vec3::ONE;
        let mut worlds = [Matrix::IDENTITY; 3];
        let mut palette = [Matrix::IDENTITY; 2];
        compose(r, &poses, &mut worlds, &mut palette).unwrap();
        assert!(palette.iter().any(|p| *p != Matrix::IDENTITY));
    }
}

#[test]
fn tick_rounding_length_and_rigid_moving_nodes_are_explicit() {
    let (json, mut bin) = skin::source();
    skin::f32_at(&mut bin, 272, 0.15);
    let b = gltf::bake_at(&models::glb(&json, bin), "ticks.glb", 10).unwrap();
    let r = AnimatedModel::read(&b.record).unwrap();
    assert_eq!(r.clip(0).unwrap().length, 2);
    assert_eq!(
        r.clip(0).unwrap().curve(0, 1).unwrap().key(1).unwrap().tick,
        2
    );
    let (json, bin) = skin::source();
    let json = skin::field(&json, "skins", "[]")
        .replace(",\n      \"skin\": 0", "")
        .replace(",\n            \"JOINTS_0\": 3", "")
        .replace(",\n            \"WEIGHTS_0\": 4", "");
    let b = gltf::bake_at(&models::glb(&json, bin), "door.glb", 1).unwrap();
    let r = AnimatedModel::read(&b.record).unwrap();
    assert_eq!(r.joint_count(), 0);
    assert_eq!(r.binding(0).unwrap().weights, u32::MAX);
    assert!(palette(&b.record, 32768).0[0].0[0][1].abs() > 0.7);
}

#[test]
fn full_bake_preserves_simulation_clips_when_warm_and_uses_its_rate() {
    use exact_game_asset_bake::{bake, Inputs, Memo, Named, Seeds};
    let input = Inputs {
        root: "art".into(),
        files: vec![("arm.gltf".into(), ARM.to_vec())],
        declared: vec![],
        named: vec![Named {
            path: "arm.gltf".into(),
            kind: exact_game_asset::Kind::Model,
            file: "models".into(),
            line: 1,
        }],
        hz: 30,
    };
    let first = bake(&input, &Memo::default(), Seeds::default()).unwrap();
    let warm = bake(&input, &first.memo, Seeds::default()).unwrap();
    assert_eq!(first.records, warm.records);
    assert_eq!(first.clips, warm.clips);
    assert_eq!(first.clips[0].length(), 30);
    #[cfg(debug_assertions)]
    assert_eq!(warm.work.decoded, 0);
}

#[test]
#[cfg(debug_assertions)]
fn each_single_file_fault_has_its_code_and_source_index() {
    let (json, bin) = skin::source();
    let mut cases = Vec::new();
    let mut bad = bin.clone();
    bad[80] = 2;
    cases.push(("A-model-joint", "vertices[0]", json.clone(), bad));
    let mut bad = bin.clone();
    skin::f32_at(&mut bad, 92, -0.5);
    cases.push(("A-model-weights", "vertices[0]", json.clone(), bad));
    cases.push((
        "A-model-influences",
        "primitives[0]",
        json.replace("\"JOINTS_0\": 3", "\"JOINTS_0\": 3, \"JOINTS_1\": 3"),
        bin.clone(),
    ));
    cases.push((
        "A-model-morph",
        "primitives[0]",
        json.replace("\"indices\": 2", "\"targets\": [], \"indices\": 2"),
        bin.clone(),
    ));
    let json_outside = skin::field(&json,"nodes",r#"[{"name":"shoulder","children":[1]},{"name":"wrist","translation":[1,0,0]},{"mesh":0,"skin":0},{}]"#).replace("\"node\": 0","\"node\": 3");
    cases.push(("A-model-target", "nodes[3]", json_outside, bin.clone()));
    let mut bad = bin.clone();
    skin::f32_at(&mut bad, 272, 0.0);
    cases.push(("A-model-key-order", "keys[1]", json.clone(), bad));
    let mut bad = bin.clone();
    skin::f32_at(&mut bad, 272, 0.01);
    cases.push(("A-model-key-order", "keys[1]", json.clone(), bad));
    let mut bad = bin.clone();
    skin::f32_at(&mut bad, 272, f32::NAN);
    cases.push(("A-model-keys", "keys[1]", json.clone(), bad));
    let mut bad = bin.clone();
    skin::f32_at(&mut bad, 276, f32::INFINITY);
    cases.push(("A-model-keys", "keys[0]", json.clone(), bad));
    let two = skin::field(
        &json,
        "skins",
        r#"[{"joints":[0,1],"inverseBindMatrices":5},{"joints":[0,1],"inverseBindMatrices":5}]"#,
    );
    let two = skin::field(
        &two,
        "nodes",
        r#"[{"children":[1]},{"translation":[1,0,0]},{"mesh":0,"skin":0},{"mesh":0,"skin":1}]"#,
    );
    let two = skin::field(&two, "scenes", r#"[{"nodes":[0,2,3]}]"#);
    cases.push(("A-model-skin-conflict", "meshes[0]", two, bin.clone()));
    for (code, index, json, bin) in cases {
        let e = gltf::bake_at(&models::glb(&json, bin), "fault.glb", 1)
            .err()
            .expect(code);
        assert_eq!(e.id, code, "{e:?}");
        assert!(
            e.message.contains(index) && e.message.contains("fault.glb"),
            "{e:?}"
        );
        assert!(!e.fix.is_empty());
    }
}

#[test]
#[cfg(debug_assertions)]
fn the_joint_limit_refuses_only_the_257th_joint() {
    let (json, bin) = skin::source();
    for count in [256, 257] {
        let mut nodes = vec![
            r#"{"children":[1]}"#.to_string(),
            r#"{"translation":[1,0,0]}"#.into(),
            r#"{"mesh":0,"skin":0}"#.into(),
        ];
        nodes.extend((3..count).map(|_| "{}".to_string()));
        let list = (0..count)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let roots = (0..count)
            .filter(|n| *n != 1)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let j = skin::field(&json, "nodes", &format!("[{}]", nodes.join(",")));
        let j = skin::field(&j, "skins", &format!(r#"[{{"joints":[{list}]}}]"#));
        let j = skin::field(&j, "scenes", &format!(r#"[{{"nodes":[{roots}]}}]"#));
        let result = gltf::bake_at(&models::glb(&j, bin.clone()), "limit.glb", 1);
        if count == 256 {
            assert_eq!(
                AnimatedModel::read(&result.unwrap().record)
                    .unwrap()
                    .joint_count(),
                256
            );
        } else {
            let e = result.err().unwrap();
            assert_eq!(e.id, "A-model-joint-limit");
            assert!(e.message.contains("skins[0]"));
        }
    }
}

#[test]
fn baked_step_and_cubic_keys_use_the_named_interpolation() {
    use exact_game_clips::{sample, Clip, Interp, Key, Kind};
    use exact_game_core::math::Quat;
    for cubic in [false, true] {
        let b = gltf::bake_at(&skin::interpolation(cubic), "interpolation.glb", 1).unwrap();
        let r = AnimatedModel::read(&b.record).unwrap();
        let c = r.clip(0).unwrap().curve(0, 1).unwrap();
        let keys = (0..c.len())
            .map(|i| {
                let k = c.key(i).unwrap();
                Key {
                    tick: k.tick,
                    value: k.value,
                    interp: if cubic {
                        Interp::Cubic {
                            out: k.out,
                            into: k.into,
                        }
                    } else {
                        Interp::Step
                    },
                }
            })
            .collect();
        let named = Clip::build("turn", 1)
            .channel("rotation", Kind::Rotation, keys)
            .finish()
            .unwrap();
        for phase in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let mut poses = [Pose::IDENTITY; 3];
            sample_nodes(
                r,
                &[InPlay {
                    clip: r.clip(0).unwrap(),
                    position: (phase * 65536.0) as u64,
                    weight: 1.0,
                }],
                0,
                &mut poses,
            )
            .unwrap();
            assert_eq!(
                poses[0].rotation,
                sample(&named, 0, phase).get::<Quat>("rotation").unwrap()
            );
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_root_motion_left_in_the_pose_is_refused_by_the_sum() {
    let extracted = gltf::bake_at(&skin::translation(0, true), "motion.glb", 1).unwrap();
    let retained = gltf::bake_at(&skin::translation(0, false), "motion.glb", 1).unwrap();
    let motion = exact_game_clips::sample(&extracted.clips[0], 0, 0.5)
        .get::<Vec3>("root")
        .unwrap();
    let judge = |record: &[u8]| palette(record, 32768).0[0].point(Vec3::ZERO) + motion == Vec3::X;
    assert!(judge(&extracted.record));
    assert!(!judge(&retained.record));
}

#[test]
#[cfg(debug_assertions)]
fn an_unused_sampler_still_refuses_nonfinite_keys() {
    let (json, mut bin) = skin::source();
    let json = skin::field(&json, "channels", "[]");
    gltf::bake_at(&models::glb(&json, bin.clone()), "unused.glb", 1).unwrap();
    skin::f32_at(&mut bin, 276, f32::NAN);
    let e = gltf::bake_at(&models::glb(&json, bin), "unused.glb", 1)
        .err()
        .unwrap();
    assert_eq!(e.id, "A-model-keys");
    assert!(e.message.contains("samplers[0]"));
}

#[test]
#[cfg(debug_assertions)]
fn seeded_inverse_bind_and_weight_loss_fail_the_geometry_judges() {
    let baked = gltf::bake_at(ARM, "arm.gltf", 1).unwrap();
    let mut wrong = baked.record.clone();
    let geometry = u32::from_le_bytes(wrong[8..12].try_into().unwrap()) as usize;
    let inverse = 40 + geometry + 3 * 56 + 56 + 20;
    wrong[inverse..inverse + 4].copy_from_slice(&0.0f32.to_le_bytes());
    let bind_judge = |b: &[u8]| palette(b, 0).1.iter().all(|m| *m == Matrix::IDENTITY);
    assert!(bind_judge(&baked.record));
    assert!(!bind_judge(&wrong));
    let baked = gltf::bake_at(&skin::translation(1, false), "blend.glb", 1).unwrap();
    let weighted = |b: &[u8]| {
        let r = AnimatedModel::read(b).unwrap();
        let matrices = palette(b, 65536).1;
        let w = r.weights(2).unwrap();
        w.joints
            .into_iter()
            .zip(w.weights)
            .fold(Vec3::ZERO, |sum, (j, w)| {
                sum + matrices[j as usize].point(Vec3::Y) * w
            })
            == Vec3::new(1.0, 1.0, 0.0)
    };
    assert!(weighted(&baked.record));
    let mut wrong = baked.record;
    let geometry = u32::from_le_bytes(wrong[8..12].try_into().unwrap()) as usize;
    let weights = 40 + geometry + 3 * 56 + 2 * 56 + 24 + 8 + 2 * 20 + 4;
    wrong[weights..weights + 4].copy_from_slice(&1.0f32.to_le_bytes());
    wrong[weights + 4..weights + 8].copy_from_slice(&0.0f32.to_le_bytes());
    assert!(!weighted(&wrong));
}
