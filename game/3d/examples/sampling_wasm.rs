//! The sampler acceptance frame for both browser toolchains.
#[path = "../tests/sampling/mod.rs"]
mod sampling;

#[no_mangle]
pub extern "C" fn sampling_frame(seed: u8) -> u32 {
    let frame = exact_gpu_device::encode(&if seed < 3 {
        sampling::frame_at(seed)
    } else {
        sampling::model::model_frame(seed - 3)
    });
    let mut out = (frame.len() as u32).to_le_bytes().to_vec();
    out.extend(frame);
    Box::leak(out.into_boxed_slice()).as_ptr() as usize as u32
}
