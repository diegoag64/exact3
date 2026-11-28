use exact_game_asset::animation::AnimatedModel;
use exact_game_asset_bake::gltf;

mod models;
#[path = "models/skin.rs"]
mod skin;

#[test]
fn weights_are_normalized_from_float_byte_and_short_accessors() {
    for (kind, rows) in [
        (
            5121,
            vec![[128.0, 128.0, 0.0, 0.0], [127.0, 127.0, 0.0, 0.0]],
        ),
        (
            5123,
            vec![[32768.0, 32768.0, 0.0, 0.0], [32767.0, 32767.0, 0.0, 0.0]],
        ),
        (
            5126,
            vec![[0.5, 0.5, 0.00005, 0.0], [f32::MAX, f32::MAX, 0.0, 0.0]],
        ),
    ] {
        for values in rows {
            let (mut json, mut bin) = skin::source();
            json = json.replace(
                "\"bufferView\": 4,\n      \"componentType\": 5126",
                &format!(
                    "\"bufferView\": 4, \"componentType\": {kind}, \"normalized\": {}",
                    kind != 5126
                ),
            );
            let raw: Vec<u8> = (0..3)
                .flat_map(|_| values)
                .flat_map(|v| match kind {
                    5121 => vec![v as u8],
                    5123 => (v as u16).to_le_bytes().to_vec(),
                    _ => v.to_le_bytes().to_vec(),
                })
                .collect();
            bin[92..92 + raw.len()].copy_from_slice(&raw);
            let b = gltf::bake_at(&models::glb(&json, bin), "weights.glb", 1).unwrap();
            let r = AnimatedModel::read(&b.record).unwrap();
            let sum: f64 = values.into_iter().map(f64::from).sum();
            let expected = values.map(|v| (f64::from(v) / sum) as f32);
            for vertex in 0..3 {
                assert_eq!(r.weights(vertex).unwrap().weights, expected);
            }
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn invalid_weight_values_refuse_with_the_vertex_index() {
    for values in [
        [-0.5, 1.5, 0.0, 0.0],
        [0.0; 4],
        [f32::NAN, 1.0, 0.0, 0.0],
        [f32::INFINITY, 0.0, 0.0, 0.0],
    ] {
        let (json, mut bin) = skin::source();
        for (i, value) in values.into_iter().enumerate() {
            skin::f32_at(&mut bin, 92 + i * 4, value);
        }
        let e = gltf::bake_at(&models::glb(&json, bin), "weights.glb", 1)
            .err()
            .unwrap();
        assert_eq!(e.id, "A-model-weights");
        assert!(e.message.contains("vertices[0]"));
    }
}

#[test]
fn surplus_inverse_bind_rows_leave_the_record_unchanged() {
    let (json, mut bin) = skin::source();
    let expected = gltf::bake_at(&models::glb(&json, bin.clone()), "bind.glb", 1)
        .unwrap()
        .record;
    bin.splice(268..268, [0u8; 64]);
    for at in [268, 288, 308, 328] {
        skin::f32_at(&mut bin, at, 1.0);
    }
    let json = json
        .replace("\"byteLength\": 308", "\"byteLength\": 372")
        .replace("\"byteLength\": 128", "\"byteLength\": 192")
        .replace("\"byteOffset\": 268", "\"byteOffset\": 332")
        .replace("\"byteOffset\": 276", "\"byteOffset\": 340")
        .replace(
            "\"count\": 2,\n      \"type\": \"MAT4\"",
            "\"count\": 3,\n      \"type\": \"MAT4\"",
        );
    assert_eq!(
        gltf::bake_at(&models::glb(&json, bin), "bind.glb", 1)
            .unwrap()
            .record,
        expected
    );
}

#[test]
fn rotation_outputs_decode_all_four_normalized_integer_types() {
    for (kind, maximum, minimum) in [
        (5120, 127i32, -128i32),
        (5121, 255, 255),
        (5122, 32767, -32768),
        (5123, 65535, 65535),
    ] {
        let (json, mut bin) = skin::source();
        let json = json.replace(
            "\"bufferView\": 7,\n      \"componentType\": 5126",
            &format!("\"bufferView\": 7, \"componentType\": {kind}, \"normalized\": true"),
        );
        let raw: Vec<u8> = [0, 0, 0, maximum, minimum, 0, 0, 0]
            .into_iter()
            .flat_map(|v| {
                if kind <= 5121 {
                    vec![v as u8]
                } else {
                    (v as u16).to_le_bytes().to_vec()
                }
            })
            .collect();
        bin[276..276 + raw.len()].copy_from_slice(&raw);
        let b = gltf::bake_at(&models::glb(&json, bin), "rotation.glb", 1).unwrap();
        let curve = AnimatedModel::read(&b.record)
            .unwrap()
            .clip(0)
            .unwrap()
            .curve(0, 1)
            .unwrap();
        assert_eq!(curve.key(0).unwrap().value, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(
            curve.key(1).unwrap().value,
            [if minimum < 0 { -1.0 } else { 1.0 }, 0.0, 0.0, 0.0]
        );
    }
}

#[test]
fn quantized_step_and_linear_rotations_are_normalized_before_validation() {
    for (kind, diagonal) in [(5120, 90i32), (5122, 23170)] {
        for interpolation in ["STEP", "LINEAR"] {
            let (json, mut bin) = skin::source();
            let json = json.replace("LINEAR", interpolation).replace(
                "\"bufferView\": 7,\n      \"componentType\": 5126",
                &format!("\"bufferView\": 7, \"componentType\": {kind}, \"normalized\": true"),
            );
            let raw: Vec<u8> = [0, 0, diagonal, diagonal, 0, diagonal, 0, diagonal]
                .into_iter()
                .flat_map(|v| {
                    if kind == 5120 {
                        vec![v as u8]
                    } else {
                        (v as i16).to_le_bytes().to_vec()
                    }
                })
                .collect();
            bin[276..276 + raw.len()].copy_from_slice(&raw);
            let baked = gltf::bake_at(&models::glb(&json, bin), "rotation.glb", 1).unwrap();
            let curve = AnimatedModel::read(&baked.record)
                .unwrap()
                .clip(0)
                .unwrap()
                .curve(0, 1)
                .unwrap();
            let half = core::f32::consts::FRAC_1_SQRT_2;
            for (key, expected) in [[0.0, 0.0, half, half], [0.0, half, 0.0, half]]
                .into_iter()
                .enumerate()
            {
                let actual = curve.key(key).unwrap().value;
                for (a, b) in actual.into_iter().zip(expected) {
                    assert!((a - b).abs() < 1e-7, "{interpolation} {kind}: {actual:?}");
                }
            }
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn a_one_key_cubic_sampler_is_refused_even_without_a_channel() {
    let (json, bin) = skin::glb_parts(&skin::interpolation(true));
    let json = json
        .replace(
            "\"count\": 2,\n      \"type\": \"SCALAR\"",
            "\"count\": 1,\n      \"type\": \"SCALAR\"",
        )
        .replace("\"count\": 6", "\"count\": 3");
    for json in [json.clone(), skin::field(&json, "channels", "[]")] {
        let e = gltf::bake_at(&models::glb(&json, bin.clone()), "cubic.glb", 1)
            .err()
            .expect("one-key cubic admitted");
        assert_eq!(e.id, "A-model-cubic-count");
        assert!(e.message.contains("samplers[0]"));
    }
}

#[test]
#[cfg(debug_assertions)]
fn a_cubic_rotation_with_opposite_signs_refuses_the_segment() {
    let (json, mut bin) = skin::glb_parts(&skin::interpolation(true));
    skin::f32_at(&mut bin, 272, 2.0);
    for i in 0..24 {
        skin::f32_at(&mut bin, 276 + i * 4, 0.0);
    }
    skin::f32_at(&mut bin, 276 + 7 * 4, 1.0);
    skin::f32_at(&mut bin, 276 + 18 * 4, 0.8);
    skin::f32_at(&mut bin, 276 + 19 * 4, 0.6);
    gltf::bake_at(&models::glb(&json, bin.clone()), "hemisphere.glb", 1).unwrap();
    skin::f32_at(&mut bin, 276 + 19 * 4, -0.6);
    let e = gltf::bake_at(&models::glb(&json, bin.clone()), "hemisphere.glb", 1)
        .err()
        .expect("wrong cubic admitted");
    assert_eq!(e.id, "A-model-cubic-sign");
    for part in [
        "animations[0]",
        "channels[0]",
        "keys[0]",
        "keys[1]",
        "continuous quaternion signs",
        "add a key",
    ] {
        assert!(e.message.contains(part), "{e:?}");
    }
    let json = json
        .replace("CUBICSPLINE", "LINEAR")
        .replace("\"count\": 6", "\"count\": 2");
    bin.copy_within(292..308, 276);
    bin.copy_within(340..356, 292);
    gltf::bake_at(&models::glb(&json, bin), "linear.glb", 1).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn root_extraction_requires_rigid_drawables_and_influences_under_one_root() {
    let (json, bin) = skin::glb_parts(&skin::translation(0, true));
    let beside = skin::field(
        &json,
        "nodes",
        r#"[{"children":[1]},{"translation":[1,0,0]},{"mesh":0,"skin":0}]"#,
    );
    let beside = skin::field(&beside, "scenes", r#"[{"nodes":[0,2]}]"#);
    gltf::bake_at(&models::glb(&beside, bin.clone()), "beside.glb", 1).unwrap();
    let separated = skin::field(
        &json,
        "nodes",
        r#"[{"children":[2]},{"translation":[1,0,0]},{"mesh":0,"skin":0}]"#,
    );
    let separated = skin::field(&separated, "scenes", r#"[{"nodes":[0,1]}]"#);
    let e = gltf::bake_at(&models::glb(&separated, bin.clone()), "roots.glb", 1)
        .err()
        .expect("unrelated root moved");
    assert_eq!(e.id, "A-model-root-scope");
    assert!(e.message.contains("animations[0]") && e.message.contains("one common root"));
    let common = skin::field(
        &json,
        "nodes",
        r#"[{"children":[1,2]},{"translation":[1,0,0]},{"mesh":0,"skin":0},{}]"#,
    );
    let common = skin::field(&common, "scenes", r#"[{"nodes":[0,3]}]"#);
    gltf::bake_at(&models::glb(&common, bin), "common.glb", 1).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn duplicate_clip_names_compare_canonical_bytes_in_both_path_orders() {
    use exact_game_asset_bake::{bake, Inputs, Memo, Named, Seeds};
    let positive = skin::translation(0, true);
    let (json, mut bin) = skin::glb_parts(&positive);
    skin::f32_at(&mut bin, 292, -0.0);
    let negative = models::glb(&json, bin);
    let mut refusals = 0;
    let mut accepted = Vec::new();
    for (a, b) in [(&positive, &negative), (&negative, &positive)] {
        let input = Inputs {
            root: "art".into(),
            files: vec![("a.glb".into(), a.clone()), ("b.glb".into(), b.clone())],
            declared: vec![],
            named: ["a.glb", "b.glb"]
                .map(|path| Named {
                    path: path.into(),
                    kind: exact_game_asset::Kind::Model,
                    file: "models".into(),
                    line: 1,
                })
                .to_vec(),
            hz: 1,
        };
        match bake(&input, &Memo::default(), Seeds::default()) {
            Err(e) => {
                assert_eq!(e.len(), 1);
                assert_eq!(e[0].fault.id, "A-model-clip-name");
                refusals += 1;
            }
            Ok(b) => accepted.push(exact_game_core::data::encode(&b.clips)),
        }
        let mut equal = input;
        equal.files[1].1 = equal.files[0].1.clone();
        bake(&equal, &Memo::default(), Seeds::default()).unwrap();
    }
    if accepted.len() == 2 {
        assert_ne!(accepted[0], accepted[1]);
    }
    assert_eq!(refusals, 2);
}

#[test]
#[cfg(debug_assertions)]
fn root_extraction_refuses_a_stationary_rigid_mesh_under_another_root() {
    let (json, bin) = skin::glb_parts(&skin::translation(0, true));
    let skinned = r#"{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4},"indices":2,"material":0}]}"#;
    let rigid =
        r#"{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1},"indices":2,"material":0}]}"#;
    let json = skin::field(&json, "meshes", &format!("[{skinned},{rigid}]"));
    let json = skin::field(
        &json,
        "nodes",
        r#"[{"children":[1,2]},{"translation":[1,0,0]},{"mesh":0,"skin":0},{"mesh":1}]"#,
    );
    let json = skin::field(&json, "scenes", r#"[{"nodes":[0,3]}]"#);
    let e = gltf::bake_at(&models::glb(&json, bin), "rigid-root.glb", 1)
        .err()
        .unwrap();
    assert_eq!(e.id, "A-model-root-scope");
}
