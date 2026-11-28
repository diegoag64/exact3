//! Exports the index-only frame loop for its link and optimized throughput reading.
#[allow(dead_code)]
#[path = "indexed_run.rs"]
mod run;
#[no_mangle]
pub extern "C" fn indexed_frames(frames: u32, characters: u32, blended: u32) -> u64 {
    run::run(frames, characters, blended)
}
