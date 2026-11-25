//! Frames drawn on this machine's adapter, and what they read back.
#![allow(dead_code)]

use exact_gpu_device::{Capabilities, Device, Frame, ReplyBody, SubmissionId};
use exact_gpu_wgpu::WgpuDevice;

/// A device on this machine's adapter, or `None` where there is none.
pub fn device() -> Option<WgpuDevice> {
    pollster::block_on(WgpuDevice::new(Capabilities::default())).ok()
}

/// Submits each frame in order on one device, and returns what each read back,
/// a frame's readbacks in the order of their ids.
pub fn draw(gpu: &mut WgpuDevice, frames: &[Frame]) -> Vec<Vec<u8>> {
    let mut read = Vec::new();
    for (n, frame) in frames.iter().enumerate() {
        gpu.submit(SubmissionId(n as u64 + 1), frame);
        // A watchdog for a hang, not a bound on time.
        let watchdog = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut got = Vec::new();
        let wanted = frame
            .commands
            .iter()
            .filter(|c| matches!(c, exact_gpu_device::Command::ReadTexture { .. }))
            .count();
        while got.len() < wanted {
            for reply in gpu.poll() {
                match reply.body {
                    ReplyBody::Readback { id, bytes, .. } => got.push((id, bytes)),
                    ReplyBody::Fault { reason, .. } => panic!("{reason}"),
                    ReplyBody::Refused(r) => panic!("{r:?}"),
                    _ => {}
                }
            }
            assert!(std::time::Instant::now() < watchdog, "GPU watchdog");
            std::thread::yield_now();
        }
        got.sort_by_key(|(id, _)| *id);
        read.extend(got.into_iter().map(|(_, bytes)| bytes));
    }
    read
}

/// Half precision to single.
pub fn half(bits: u16) -> f32 {
    let (sign, exponent, fraction) = (bits >> 15, (bits >> 10) & 31, (bits & 1023) as f32);
    let magnitude = match exponent {
        0 => fraction * (2.0f32).powi(-24),
        31 => f32::INFINITY,
        e => (1.0 + fraction / 1024.0) * (2.0f32).powi(e as i32 - 15),
    };
    if sign == 1 {
        -magnitude
    } else {
        magnitude
    }
}
