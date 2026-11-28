//! Runs the stationary arrival sequence inside the page's WebAssembly module.
#[path = "mod.rs"]
mod arrival;
#[path = "../common/mod.rs"]
mod common;
use common::*;
use exact_game_2d::Sprites;
use exact_game_core::{math::Pose, *};
use exact_game_fx::{Emit, Id, Named};
use exact_gpu_device::{Command, Frame};

#[no_mangle]
pub extern "C" fn particle_arrivals() -> u32 {
    let mut bytes = Vec::new();
    for (target, frame, _) in arrival::frames(0, false) {
        for frame in [target, frame] {
            let encoded = exact_gpu_device::encode(&frame);
            bytes.extend_from_slice(&(encoded.len() as u32).to_le_bytes());
            bytes.extend(encoded);
        }
    }
    let mut packet = (bytes.len() as u32).to_le_bytes().to_vec();
    packet.extend(bytes);
    Box::leak(packet.into_boxed_slice()).as_ptr() as usize as u32
}
