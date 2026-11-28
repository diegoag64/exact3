//! Materialize descriptors through the renderer's first frame with no device.
use exact_game_core::{
    Game, Identity, Input, Registration, Settings, Sim, Size, View, ViewId, World,
};
use exact_game_render_core::{PassTarget, Renderer, ScheduledPass};
use exact_gpu_device::{Frame, Handle, PresentTarget, SurfaceId};

struct Empty;

impl Game for Empty {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn view(_: &exact_game_core::Read, v: &mut exact_game_core::ViewTick) {
        v.camera(exact_game_core::Camera::new(
            exact_game_core::math::Pose::IDENTITY,
            exact_game_core::Lens::orthographic(4.),
        ));
    }
}

pub fn capture(renderer: &mut Renderer, linear_clear: bool) -> Frame {
    let mut world = Sim::new::<Empty>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 8.,
            height: 8.,
        },
        1.,
    );
    renderer.advance(&mut world, &mut [&mut view], 0, &Settings::default());
    let target = PresentTarget::Surface {
        surface: SurfaceId(0),
        texture: Handle::new(0, 1),
    };
    let pass = ScheduledPass::color();
    let passes = if linear_clear {
        vec![
            pass.named("post.scene")
                .target(PassTarget::Linear("post.scene", [8; 2])),
            pass,
        ]
    } else {
        vec![pass]
    };
    renderer.frame_scheduled(&world, &view, 1., target, &passes)
}

/// Writes the frame and the name of each module it creates, in order: the producers'
/// and, when a pixel view is attached, the renderer's pixel clear for each kind of target
/// the frame clears (encoded, and linear when the frame has a linear pass).
pub fn record(out: &std::path::Path, case: &str, r: &mut Renderer, linear: bool, pixel: bool) {
    let mut names = r.shaders().into_iter().map(|s| s.name).collect::<Vec<_>>();
    if pixel {
        names.push("pixel-clear");
        if linear {
            names.push("pixel-clear");
        }
    }
    let names = names.join("\n");
    let mut frame = capture(r, linear);
    let mut arena = Vec::new();
    let mut copy = |range: &mut exact_gpu_device::ByteRange| {
        let data = &frame.bytes[range.offset as usize..][..range.length as usize];
        range.offset = u32::try_from(arena.len()).unwrap();
        arena.extend_from_slice(data);
    };
    use exact_gpu_device::Command::*;
    frame.commands.retain_mut(|c| {
        match c {
            CreateShaderModule(_, code, _) => copy(code),
            CreateRenderPipeline(_, desc) => {
                copy(&mut desc.vertex_entry);
                if let Some(r) = &mut desc.fragment_entry {
                    copy(r);
                }
            }
            CreatePipelineLayout(..) | CreateBindGroupLayout(..) => (),
            _ => return false,
        }
        true
    });
    frame.bytes = arena;
    let bytes = exact_gpu_device::encode(&frame);
    std::fs::write(out.join(format!("{case}.names")), names).unwrap();
    std::fs::write(out.join(format!("{case}.frame")), bytes).unwrap();
}
