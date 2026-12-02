use exact_gpu_device::*;
mod support;
// Each frame validated here is held to the check of every draw.
use support::validate;
#[test]
fn unattached_and_detached_present_seeds_name_the_surface() {
    let mut table = ResourceTable::new(1, Capabilities::default());
    let frame = Frame {
        commands: vec![
            Command::CreateTexture(
                Handle::new(1, 1),
                TextureDesc {
                    size: Size {
                        width: 1,
                        height: 1,
                    },
                    format: Format::Rgba8Unorm,
                    usage: TextureUsage::RENDER_ATTACHMENT,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::Present {
                target: PresentTarget::Surface {
                    surface: SurfaceId(17),
                    texture: Handle::new(1, 1),
                },
            },
        ],
        bytes: vec![],
    };
    for attached in [false, true, false] {
        if attached {
            table.attach(SurfaceId(17));
        } else {
            table.detach(SurfaceId(17));
        }
        match validate(&frame, &table) {
            Ok(_) => assert!(attached),
            Err(e) => {
                assert!(!attached);
                assert!(
                    e.reason
                        .contains("surface 17 is not attached; fix: attach surface 17")
                );
            }
        }
    }
}
