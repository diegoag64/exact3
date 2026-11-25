//! Test-only lit frames for the native/browser comparison.
#[allow(dead_code)]
#[path = "../tests/lit_scene/mod.rs"]
mod lit_scene;
#[no_mangle]
pub extern "C" fn lit_frames() -> u32 {
    let frames = [
        lit_scene::frame().0,
        lit_scene::options::<false>(true).0,
        lit_scene::options::<true>(false).0,
    ];
    let mut bytes = Vec::new();
    for frame in frames {
        let frame = exact_gpu_device::encode(&frame);
        bytes.extend((frame.len() as u32).to_le_bytes());
        bytes.extend(frame);
    }
    let mut out = (bytes.len() as u32).to_le_bytes().to_vec();
    out.extend(bytes);
    Box::leak(out.into_boxed_slice()).as_ptr() as usize as u32
}
