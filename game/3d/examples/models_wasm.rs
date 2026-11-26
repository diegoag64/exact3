//! Generated rigid models, shared by the native and browser acceptance.
#[path = "../tests/model_scene/mod.rs"]
mod scene;
#[no_mangle]
pub extern "C" fn lit3d_frames() -> u32 {
    let mut bytes = Vec::new();
    for frame in scene::frames() {
        let frame = exact_gpu_device::encode(&frame);
        bytes.extend((frame.len() as u32).to_le_bytes());
        bytes.extend(frame);
    }
    let mut out = (bytes.len() as u32).to_le_bytes().to_vec();
    out.extend(bytes);
    Box::leak(out.into_boxed_slice()).as_ptr() as usize as u32
}
