#![cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
mod lit_scene;
use exact_game_core::Settings;
use exact_game_mesh::Mesh;
use exact_game_render_core::*;
#[cfg(debug_assertions)]
use exact_gpu_device::Command;
use exact_gpu_device::{Capabilities, Device, Frame, ReplyBody, SubmissionId};
use exact_gpu_wgpu::WgpuDevice;
struct Triangle {
    clockwise: bool,
    registered: Option<(PipelineId, GeometryId)>,
}
impl Producer for Triangle {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("culled-triangle");
        r.look::<Mesh>();
        let mut shader = String::from("@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position) vec4f { let p=array(vec2f(-1,-1),vec2f(1,-1),vec2f(0,1)); return vec4f(p[i],0.5,1); } @fragment fn fragment()->@location(0) vec4f { return vec4f(1,0,0,1); }");
        if self.clockwise {
            shader = shader.replace("p[i]", "p[2u-i]");
        }
        r.shader(shader);
        self.registered = Some((
            r.pipeline(
                Pipeline::new(Role::Color, "vertex", &[VertexFormat::Float32])
                    .fragment("fragment")
                    .cull_back(),
            ),
            r.geometry(&[VertexFormat::Float32], vec![0; 12], None),
        ));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, _) in c.of::<Mesh>() {
            out.set(owner, 0, Draw::new(0));
        }
    }
    fn draw(&self, _: Role, p: &mut Pass<'_>) {
        let (pipeline, geometry) = self.registered.unwrap();
        p.draw(Batch::new(pipeline, geometry));
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn frame(clockwise: bool) -> Frame {
    let (mut sim, mut view, _) = lit_scene::prepare::<false>(false);
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Triangle {
        clockwise,
        registered: None,
    });
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    lit_scene::draw(&sim, &view, &mut renderer, true)
}
fn pixel(frame: &Frame) -> [u8; 4] {
    let mut gpu = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
    gpu.submit(SubmissionId(1), frame);
    let watchdog = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        for reply in gpu.poll() {
            match reply.body {
                ReplyBody::Readback { bytes, .. } => {
                    return bytes[(16 * 32 + 16) * 4..(16 * 32 + 17) * 4]
                        .try_into()
                        .unwrap()
                }
                ReplyBody::Refused(r) => panic!("{r:?}"),
                ReplyBody::Fault { reason, .. } => panic!("{reason}"),
                _ => {}
            }
        }
        assert!(std::time::Instant::now() < watchdog, "GPU watchdog");
    }
}
#[test]
fn back_faces_are_culled_and_front_faces_draw() {
    assert_eq!(pixel(&frame(false)), [255, 0, 0, 255]);
    assert_eq!(pixel(&frame(true)), [0, 0, 0, 255]);
}
#[test]
#[cfg(debug_assertions)]
fn seeded_dropped_culling_is_refused_by_the_same_pixel() {
    let mut frame = frame(true);
    for command in &mut frame.commands {
        if let Command::CreateRenderPipeline(_, pipeline) = command {
            pipeline.cull = exact_gpu_device::Cull::None;
        }
    }
    assert_ne!(pixel(&frame), [0, 0, 0, 255]);
}
