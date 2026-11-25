//! The layered example's frames and hostile commands as wasm, for the browser check
//! (`game/2d/tests/layered.mjs`). It ships with no game.
#[allow(dead_code)]
#[path = "../tests/layered/mod.rs"]
mod layered;

/// The script's frames, written with `bound` bytes a frame into layers: the whole's
/// length, then each frame encoded after its length. The memory is not freed.
#[no_mangle]
pub extern "C" fn layered_frames(bound: u32) -> u32 {
    leak(layered::encoded(layered::frames(bound)))
}

/// The hostile frames, as `layered_frames` lays frames out.
#[no_mangle]
pub extern "C" fn layered_hostile() -> u32 {
    leak(layered::encoded(
        layered::hostile().into_iter().map(|h| h.0),
    ))
}

fn leak(bytes: Vec<u8>) -> u32 {
    let mut out = (bytes.len() as u32).to_le_bytes().to_vec();
    out.extend(bytes);
    Box::leak(out.into_boxed_slice()).as_ptr() as usize as u32
}
