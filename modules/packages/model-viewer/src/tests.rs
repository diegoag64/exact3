use super::*;
use exact_module_door::views::ViewIncarnation;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::BTreeSet;

fn make_glb(json_body: &str) -> Vec<u8> {
    let mut j = json_body.as_bytes().to_vec();
    while !j.len().is_multiple_of(4) {
        j.push(b' ');
    }
    let total = (20 + j.len()) as u32;
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&(j.len() as u32).to_le_bytes());
    out.extend_from_slice(&GLB_JSON_CHUNK.to_le_bytes());
    out.extend_from_slice(&j);
    out
}

#[test]
fn validates_glb2_pbr_and_preserves_pipeline_across_resize() {
    let glb = make_glb(
        r#"{"asset":{"version":"2.0"},"extensionsUsed":["EXT_meshopt_compression"],"buffers":[{"byteLength":1024}],"materials":[{"pbrMetallicRoughness":{"baseColorFactor":[1,1,1,1]}}]}"#,
    );
    let summary = validate_glb_asset(&glb).unwrap();
    assert_eq!(summary.version, 2);
    assert!(summary.uses_meshopt);
    assert_eq!(summary.pbr_material_count, 1);

    let mut surf = ModelSurfaceState::default();
    assert_eq!(surf.ensure_pipeline(), 1);
    surf.resize_swapchain(800, 600);
    surf.resize_swapchain(1280, 720);
    assert_eq!(surf.pipeline_builds(), 1);
    assert!(surf.set_camera(45_000, 15_000));
    assert!(!surf.set_camera(45_000, 15_000));
    surf.destroy_nonblocking();
    assert!(surf.is_destroyed());
}

#[test]
fn seeded_meshopt_ram_bomb_refused_and_reducer_pure() {
    schema().validate().unwrap();
    let bomb = make_glb(
        r#"{"asset":{"version":"2.0"},"extensionsUsed":["EXT_meshopt_compression"],"buffers":[{"byteLength":536870912}]}"#,
    );
    assert!(matches!(
        validate_glb_asset(&bomb),
        Err(ModelViewerError::MeshoptRamAmplificationExceeded { .. })
    ));

    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: "exact-gpu-device".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![ReducerInput::ViewInput {
        view_incarnation: ViewIncarnation {
            session_id: 1,
            generation: 1,
            view_id: 1,
            incarnation: 1,
        },
        command_name: "playAnimation".into(),
        payload: json!({ "clip": "idle" }),
    }]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&ModelViewerReducer, &sched, 0).unwrap();
}
