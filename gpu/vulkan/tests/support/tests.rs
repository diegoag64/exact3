use super::*;
use std::time::{Duration, Instant};

pub(super) fn clear(clear: [f32; 4]) -> Frame {
    let texture = Handle::new(0, 1);
    let view = Handle::new(0, 1);
    Frame {
        commands: vec![
            Command::CreateTexture(
                texture,
                TextureDesc {
                    size: Size {
                        width: 3,
                        height: 2,
                    },
                    format: Format::Rgba8Unorm,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureView(view, texture),
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    view,
                    resolve: None,
                    load: ColorLoad::Clear(clear.map(Scalar::new)),
                    store: Store::Store,
                }],
                depth: None,
                reads: vec![],
                pass: 0,
            }),
            Command::EndRenderPass,
            Command::ReadTexture { texture, into: 1 },
        ],
        bytes: vec![],
    }
}

fn check_clear(color: [f32; 4]) {
    let mut device = VulkanDevice::new(Capabilities::default()).unwrap();
    device.submit(SubmissionId(1), &clear(color));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut committed = false;
    loop {
        for reply in device.poll() {
            assert_eq!((reply.generation, reply.submission), (1, SubmissionId(1)));
            match reply.body {
                ReplyBody::Committed => committed = true,
                ReplyBody::Readback { bytes, .. } => {
                    assert!(committed);
                    assert_eq!(bytes, [255, 0, 0, 255].repeat(6), "clear pixels");
                    return;
                }
                ReplyBody::PassTime { .. } => {}
                // A frame with a picture is answered once more: nothing here observes a display.
                ReplyBody::Presentation(exact_gpu_device::Presentation::NotReported) => {}
                other => panic!("unexpected reply {other:?}"),
            }
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
#[ignore = "requires a Vulkan driver"]
fn offscreen_clear_reads_back() {
    check_clear([1., 0., 0., 1.]);
}

#[test]
#[ignore = "requires a Vulkan driver"]
#[should_panic(expected = "clear pixels")]
fn seeded_changed_clear_is_refused_by_readback() {
    check_clear([0., 0., 1., 1.]);
}
