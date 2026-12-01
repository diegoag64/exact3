//! The digests of the fixed command stream's two seconds, for a host that loads this
//! as a module (`scripts/digest-wasm.mjs`).

#[path = "../tests/common/stream.rs"]
mod stream;

#[no_mangle]
pub extern "C" fn audio_digest() -> u64 {
    stream::digest()
}

#[no_mangle]
pub extern "C" fn audio_heard_digest() -> u64 {
    stream::heard_digest()
}
