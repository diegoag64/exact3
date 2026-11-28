#![cfg(not(target_arch = "wasm32"))]
use exact_gpu_device::*;
use exact_gpu_wgpu::WgpuDevice;
#[path = "fixtures/blend_constant.rs"]
mod fixture;
fn read(frame: &Frame) -> Vec<u8> {
    let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    device.submit(SubmissionId(1), frame);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        for reply in device.poll() {
            match reply.body {
                ReplyBody::Readback { bytes, .. } => return bytes,
                ReplyBody::Refused(r) => panic!("{r:?}"),
                ReplyBody::Fault { reason, .. } => panic!("{reason}"),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < deadline);
    }
}
#[test]
fn blend_constant_matches_arithmetic() {
    assert_eq!(read(&fixture::frame()), fixture::expected());
}
#[test]
fn seeded_ignored_blend_constant_fails_the_arithmetic() {
    assert_ne!(read(&fixture::ignoring_constants()), fixture::expected());
}
/// The seed: a constant that makes a product fall between steps, on which
/// a driver that rounds each product and one that rounds the sum may
/// differ, is refused by the fixture's derivation.
#[test]
#[should_panic(expected = "not a whole step")]
fn seeded_a_product_between_steps_is_refused_by_the_fixture() {
    fixture::expected_with([
        [0.3, 0.55, 0.7, 0.9],
        [1.0, 0.0, 8. / 17., 3. / 17.],
        [1.0, 0.0, 1.0, 1.0],
        [2. / 17., 14. / 17., 0.0, 5. / 17.],
    ]);
}
