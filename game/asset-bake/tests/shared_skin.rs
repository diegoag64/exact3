use exact_game_asset::animation::AnimatedModel;
use exact_game_asset::skeleton::{compose, Matrix};
use exact_game_asset_bake::gltf;
use exact_game_core::math::{Pose, Vec3};

mod models;
#[path = "models/skin.rs"]
mod skin;

fn shared(equal: bool) -> (String, Vec<u8>) {
    let (json, bin) = skin::source();
    let mesh = r#"{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4},"indices":2,"material":0}]}"#;
    let json = skin::field(&json, "meshes", &format!("[{mesh},{mesh}]"));
    let json = skin::field(
        &json,
        "nodes",
        r#"[{"children":[1]},{"translation":[1,0,0]},{"mesh":0,"skin":0},{"mesh":1,"skin":1}]"#,
    );
    let json = skin::field(&json, "scenes", r#"[{"nodes":[0,2,3]}]"#);
    let bind = if equal {
        ",\"inverseBindMatrices\":5"
    } else {
        ""
    };
    (
        skin::field(
            &json,
            "skins",
            &format!(r#"[{{"joints":[0,1],"inverseBindMatrices":5}},{{"joints":[0,1]{bind}}}]"#),
        ),
        bin,
    )
}

#[test]
fn palette_entries_are_unique_node_and_inverse_bind_pairs() {
    for equal in [true, false] {
        let (json, bin) = shared(equal);
        let b = gltf::bake_at(&models::glb(&json, bin), "shared.glb", 1).unwrap();
        let r = AnimatedModel::read(&b.record).unwrap();
        assert_eq!(r.joint_count(), if equal { 2 } else { 3 });
        assert_eq!(r.weights(1).unwrap().joints[0], 1);
        assert_eq!(r.weights(4).unwrap().joints[0], if equal { 1 } else { 2 });
        let poses: Vec<Pose> = (0..r.node_count())
            .map(|n| r.rest_pose(n).unwrap())
            .collect();
        let mut worlds = vec![Matrix::IDENTITY; poses.len()];
        let mut palette = vec![Matrix::IDENTITY; r.joint_count() as usize];
        compose(r, &poses, &mut worlds, &mut palette).unwrap();
        assert_eq!(&palette[..2], &[Matrix::IDENTITY; 2]);
        if !equal {
            assert_eq!(r.joint(1).unwrap().node, r.joint(2).unwrap().node);
            assert_eq!(palette[2].point(Vec3::ZERO), Vec3::X);
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn a_duplicate_pair_is_refused_by_the_record() {
    let (json, bin) = shared(false);
    let mut b = gltf::bake_at(&models::glb(&json, bin), "shared.glb", 1)
        .unwrap()
        .record;
    let geometry = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
    let joints = 40 + geometry + 4 * 56;
    b.copy_within(joints + 56..joints + 112, joints + 112);
    assert_eq!(
        AnimatedModel::read(&b).unwrap_err(),
        exact_game_asset::Refused::Order
    );
}

#[test]
#[cfg(debug_assertions)]
fn the_palette_limit_counts_pairs_including_repeated_nodes() {
    for count in [255, 256] {
        let (json, mut bin) = shared(false);
        let mut nodes = vec![
            r#"{"children":[1]}"#.to_string(),
            "{}".into(),
            r#"{"mesh":0,"skin":0}"#.into(),
            r#"{"mesh":1,"skin":1}"#.into(),
        ];
        nodes.extend((4..count).map(|_| "{}".into()));
        let list = (0..count)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let roots = (0..count)
            .filter(|n| *n != 1)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let json = skin::field(&json, "nodes", &format!("[{}]", nodes.join(",")));
        let json = skin::field(&json, "scenes", &format!(r#"[{{"nodes":[{roots}]}}]"#));
        let json = skin::field(
            &json,
            "skins",
            &format!(r#"[{{"joints":[{list}]}},{{"joints":[0,1],"inverseBindMatrices":5}}]"#),
        );
        skin::f32_at(&mut bin, 204 + 48, -1.0);
        let result = gltf::bake_at(&models::glb(&json, bin), "limit.glb", 1);
        if count == 255 {
            assert_eq!(
                AnimatedModel::read(&result.unwrap().record)
                    .unwrap()
                    .joint_count(),
                256
            );
        } else {
            let e = result.err().unwrap();
            assert_eq!(e.id, "A-model-joint-limit");
            assert!(e.message.contains("skins[1].joints[1]"));
        }
    }
}
