//! Animated model frames shared with native device acceptance.
#[path = "../tests/socket_scene/mod.rs"]
mod socket_scene;
#[no_mangle]
pub extern "C" fn lit3d_frames() -> u32 {
    let mut bytes = Vec::new();
    for frame in socket_scene::frames() {
        let frame = exact_gpu_device::encode(&frame);
        bytes.extend((frame.len() as u32).to_le_bytes());
        bytes.extend(frame);
    }
    let mut out = (bytes.len() as u32).to_le_bytes().to_vec();
    out.extend(bytes);
    Box::leak(out.into_boxed_slice()).as_ptr() as usize as u32
}

#[no_mangle]
pub extern "C" fn animation_cpu(loops: u32) -> u32 {
    socket_scene::benchmark(loops)
}

#[path = "../tests/palette_work/mod.rs"]
mod palette_work;
#[no_mangle]
pub extern "C" fn palette_stage(stage: u32, frames: u32) -> u32 {
    palette_work::run(stage, frames)
}
