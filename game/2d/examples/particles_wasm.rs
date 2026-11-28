#![allow(unexpected_cfgs)]
//! The particle producer's warm frames for its page reading.
#[allow(dead_code)]
#[path = "../tests/particle_measure/mod.rs"]
mod reading;

#[cfg(exact_particles_arrival)]
#[path = "../tests/particle_arrival/wasm.rs"]
mod arrivals;

/// Encoded frames after their byte lengths, prefixed by the packet's byte length.
#[no_mangle]
pub extern "C" fn particle_frames(slots: u32, repeats: u32) -> u32 {
    let bytes = reading::encoded(slots, repeats);
    let mut packet = (bytes.len() as u32).to_le_bytes().to_vec();
    packet.extend(bytes);
    Box::leak(packet.into_boxed_slice()).as_ptr() as usize as u32
}

/// Reading a report selects the CPU particle evaluator in this measuring fixture.
#[cfg(exact_particles_report)]
#[no_mangle]
pub extern "C" fn particle_report_count() -> u32 {
    let (renderer, sim, view) = reading::prepared(24);
    renderer.report(&sim, &view, 0.5).seen.len() as u32
}
