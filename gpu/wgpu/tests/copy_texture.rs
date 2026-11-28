#![cfg(not(target_arch = "wasm32"))]
use exact_gpu_device::*;
use exact_gpu_wgpu::WgpuDevice;
#[path = "fixtures/copy_texture.rs"]
mod fixture;
fn read(frame: &Frame) -> Vec<Vec<u8>> {
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    device.submit(SubmissionId(1), frame);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let n = frame
        .commands
        .iter()
        .filter(|c| matches!(c, Command::ReadTexture { .. }))
        .count();
    let mut reads = vec![None; n];
    while reads.iter().any(Option::is_none) {
        for reply in device.poll() {
            match reply.body {
                ReplyBody::Readback { id, bytes, .. } => reads[id as usize] = Some(bytes),
                ReplyBody::Refused(r) => panic!("{r:?}"),
                ReplyBody::Fault { reason, .. } => panic!("{reason}"),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < deadline);
    }
    reads.into_iter().flatten().collect()
}
#[test]
fn copied_regions_match_arithmetic() {
    assert_eq!(read(&fixture::frame()), fixture::expected());
}
#[test]
fn seeded_misplaced_copy_fails_the_arithmetic() {
    assert_ne!(read(&fixture::misplaced()), fixture::expected());
}
#[test]
fn a_discarded_texture_copies_as_zero() {
    assert_eq!(read(&fixture::discarded()), fixture::discarded_expected());
}
