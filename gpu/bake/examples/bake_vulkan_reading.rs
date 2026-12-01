//! The matched quad and three unseen first-frame variants for LLP 1187 §3.
#[path = "../../measurements/pipelines.rs"]
mod launch;
#[path = "../../measurements/quad_recording.rs"]
mod quads;

use exact_gpu_bake::{SpirvValidator, bake_vulkan, rewrite_frames_source_only};
use exact_gpu_device::*;
use exact_gpu_manifest::encode_vulkan_manifest;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

fn main() {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("fixture directory"));
    fs::create_dir_all(&dir).unwrap();
    let tool = SpirvValidator::open(std::env::var_os("EXACT_SPIRV_VAL").unwrap()).unwrap();
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    let write = |label: &str, frame: Frame| {
        let (keyed, sources) = rewrite_frames_source_only(std::slice::from_ref(&frame)).unwrap();
        let keyed = &keyed[0];
        let mut handles = BTreeMap::new();
        let mut entries = BTreeMap::new();
        for c in &keyed.commands {
            match c {
                Command::CreateBakedShaderModule(h, key, _) => {
                    handles.insert(*h, *key);
                }
                Command::CreateRenderPipeline(_, p) => {
                    let key = handles[&p.shader];
                    let source = sources.iter().find(|s| s.key == key).unwrap();
                    let entry = bake_vulkan(&source.wgsl, &[&p.vertices], &tool).unwrap();
                    assert_eq!(entry.reflection.key, key);
                    entries.insert(key, entry);
                }
                _ => {}
            }
        }
        fs::write(
            dir.join(format!("{label}.exm")),
            encode_vulkan_manifest(&entries.into_values().collect::<Vec<_>>()).unwrap(),
        )
        .unwrap();
        fs::write(dir.join(format!("{label}.vulkan")), encode(keyed)).unwrap();
        fs::write(dir.join(format!("{label}.wgpu")), encode(&frame)).unwrap();
    };
    write("quad", quads::quad_frame());
    for process in 0..3 {
        write(
            &format!("cold{process}"),
            launch::pipelines(nonce.wrapping_add(process * 24)),
        );
    }
    fs::copy(dir.join("quad.wgpu"), dir.join("wgpu.frame")).unwrap();
}
