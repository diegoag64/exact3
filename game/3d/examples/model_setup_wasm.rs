//! Model catalogue refusal acceptance on wasm.
#[path = "../tests/model_setup/mod.rs"]
mod setup;

#[no_mangle]
pub extern "C" fn model_setup_verdicts() -> u64 {
    setup::verdicts()
}
