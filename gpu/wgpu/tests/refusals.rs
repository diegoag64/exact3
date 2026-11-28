//! The reference refuses each malformed frame of the refusal corpus by the
//! validator's name, committing nothing, and runs the others.
#![cfg(not(target_arch = "wasm32"))]
use exact_gpu_device::*;
use exact_gpu_wgpu::WgpuDevice;
#[path = "fixtures/refusals.rs"]
mod fixture;

#[test]
fn the_reference_refuses_each_malformed_frame_by_name() {
    let cases = fixture::cases();
    for (i, c) in cases.iter().enumerate() {
        // A device a frame: an accepted frame's objects stay in its table.
        let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
        let id = SubmissionId(i as u64 + 1);
        device.submit(id, &c.frame);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let body = loop {
            if let Some(r) = device.poll().into_iter().find(|r| {
                r.submission == id
                    && matches!(
                        r.body,
                        ReplyBody::Refused(_) | ReplyBody::Committed | ReplyBody::Fault { .. }
                    )
            }) {
                break r.body;
            }
            assert!(std::time::Instant::now() < deadline, "{}", c.name);
        };
        match (body, c.refusal) {
            (ReplyBody::Committed, None) => {}
            (ReplyBody::Refused(r), Some(name)) => {
                assert!(r.reason.starts_with(name), "{}: {r:?}", c.name)
            }
            (body, want) => panic!("{}: {body:?} where {want:?} was due", c.name),
        }
    }
    eprintln!(
        "reference: {} frames as the validator names them",
        cases.len()
    );
}
