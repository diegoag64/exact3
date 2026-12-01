//! Named targets, pass participation and three depth inputs, checked by pixels.
#![cfg(not(target_arch = "wasm32"))]
use crate::common;
use common::device::*;
use common::*;
use exact_game_2d::Sprite;
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::{Capabilities, Command, Frame};

const FLAT: [VertexFormat; 1] = [VertexFormat::Float32x2];
const PAINT: &str = r#"
@vertex fn near(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p,0.8,1.0); }
@vertex fn far(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p,0.1,1.0); }
@vertex fn middle(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p,0.5,1.0); }
@fragment fn red() -> @location(0) vec4f { return vec4f(1,0,0,1); }
@fragment fn blue() -> @location(0) vec4f { return vec4f(0,0,1,1); }
@fragment fn green() -> @location(0) vec4f { return vec4f(0,1,0,1); }
"#;
struct Paint {
    named: bool,
    held: Option<([PipelineId; 3], GeometryId)>,
}
impl Producer for Paint {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("paint");
        r.look::<Sprite>();
        r.shader(PAINT);
        if self.named {
            r.passes(&["scene"]);
        }
        let geometry = r.geometry(&FLAT, quad(1.0), None);
        let pipelines = [("near", "red"), ("far", "blue"), ("middle", "green")]
            .map(|(v, f)| r.pipeline(Pipeline::new(Role::Color, v, &FLAT).fragment(f)));
        self.held = Some((pipelines, geometry));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, _) in c.of::<Sprite>() {
            out.set(owner, 0, Draw::new(0));
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (pipelines, geometry) = self.held.unwrap();
        let index = match pass.name() {
            "b" => 1,
            "again" | "view" => 2,
            _ => 0,
        };
        pass.draw(Batch::new(pipelines[index], geometry));
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
#[derive(Default)]
struct Invert(Option<(PipelineId, GeometryId)>);
impl Producer for Invert {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("invert");
        r.look::<Ring>();
        r.passes(&["view"]);
        r.shader(
            r#"
@group(2) @binding(0) var scene: texture_2d<f32>;
@vertex fn vertex(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p,0.9,1.0); }
@fragment fn fragment(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return vec4f(vec3f(1.0) - textureLoad(scene,vec2i(p.xy),0).rgb,1.0);
}
"#,
        );
        // One triangle covers the target.
        let vertices = [-1f32, -1.0, 3.0, -1.0, -1.0, 3.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let geometry = r.geometry(&FLAT, vertices, None);
        let pipeline = r.pipeline(
            Pipeline::new(Role::Color, "vertex", &FLAT)
                .fragment("fragment")
                .samples(0, "scene", Sampled::Color),
        );
        self.0 = Some((pipeline, geometry));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, _) in c.of::<Ring>() {
            out.set(owner, 0, Draw::new(0));
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (p, g) = self.0.unwrap();
        pass.draw(Batch::new(p, g));
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn named_read(mut frame: Frame, pass: usize) -> Frame {
    let view = frame
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::BeginRenderPass(p) => Some(p.colors[0].view),
            _ => None,
        })
        .nth(pass)
        .unwrap();
    let texture = frame
        .commands
        .iter()
        .find_map(|c| match c {
            Command::CreateTextureView(v, t) if *v == view => Some(*t),
            _ => None,
        })
        .unwrap();
    for command in &mut frame.commands {
        if let Command::CreateTexture(t, desc) = command {
            if *t == texture {
                desc.usage = desc.usage | exact_gpu_device::TextureUsage::COPY_SRC;
            }
        }
    }
    frame.commands.insert(
        frame.commands.len() - 1,
        Command::ReadTexture { texture, into: 1 },
    );
    frame
}
fn targets(test: &str, fault: Option<RenderFault>, three: bool) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let (mut sim, mut view) = (stage(1), view(256, 256));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Paint {
        named: false,
        held: None,
    });
    inject(&mut r, fault);
    advance(&mut r, &mut sim, &mut [&mut view], 2);
    let a = PassTarget::Color("a", [256, 256]);
    let mut schedule = vec![ScheduledPass::color().named("a").target(a)];
    if three {
        schedule.push(
            ScheduledPass::color()
                .named("b")
                .target(PassTarget::Color("b", [256, 256])),
        );
        schedule.push(
            ScheduledPass::color()
                .named("again")
                .target(a)
                .clear(None, false),
        );
    } else {
        schedule.push(ScheduledPass::color().named("view").clear(None, false));
    }
    let frame = r.frame_scheduled(&sim, &view, 1.0, target(0, 1), &schedule);
    let pixels = if three {
        pixels(&submit(&mut device, &named_read(frame, 2))?.unwrap())
    } else {
        draw(&mut device, frame, 0)?
    };
    let want = if three {
        [255, 0, 0, 255]
    } else {
        [0, 255, 0, 255]
    };
    ensure!(
        pixels.iter().all(|p| *p == want),
        "target depth leaked or was discarded: centre {:?}, wanted {want:?}",
        pixels[128 * 256 + 128]
    );
    Ok(())
}
#[test]
fn three_passes_keep_each_named_targets_depth() {
    targets("three_passes_keep_each_named_targets_depth", None, true).unwrap();
}
#[test]
fn a_named_target_does_not_supply_the_views_depth() {
    targets(
        "a_named_target_does_not_supply_the_views_depth",
        None,
        false,
    )
    .unwrap();
}
fn inversion(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let (mut sim, mut view) = (stage(1), view(256, 256));
    direct(&mut sim, 0, |actor| actor.lit = 1);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Paint {
        named: true,
        held: None,
    });
    r.add(Invert::default());
    inject(&mut r, fault);
    advance(&mut r, &mut sim, &mut [&mut view], 2);
    let schedule = [
        ScheduledPass::color()
            .named("scene")
            .target(PassTarget::Color("scene", [256, 256])),
        ScheduledPass::color().named("view").reads(&["scene"]),
    ];
    let report = r.report_scheduled(&sim, &view, 1.0, &schedule);
    let before = r.counters();
    let frame = r.frame_scheduled(&sim, &view, 1.0, target(0, 1), &schedule);
    ensure!(
        r.counters().draws - before.draws == 2 && report.totals.draws == 2,
        "scene producers did not draw once"
    );
    let pixels = draw(&mut device, frame, 0)?;
    ensure!(
        pixels.iter().all(|p| *p == [0, 255, 255, 255]),
        "effect did not invert the scene"
    );
    Ok(())
}
#[test]
fn only_the_effect_draws_in_the_view_pass() {
    inversion("only_the_effect_draws_in_the_view_pass", None).unwrap();
}

#[derive(Default)]
struct Cascades(Option<(PipelineId, GeometryId)>);
impl Producer for Cascades {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("cascades");
        r.look::<common::yard::Ground>();
        r.shader(
            r#"
@group(2) @binding(0) var a: texture_depth_2d;
@group(2) @binding(1) var b: texture_depth_2d;
@group(2) @binding(2) var c: texture_depth_2d;
struct Out { @builtin(position) position: vec4f, @location(0) world: vec3f }
@vertex fn vertex(@location(0) p: vec2f, @builtin(instance_index) i: u32) -> Out {
    var o: Out; o.world=exact_world(exact_pose(exact_record(i).pose),vec3f(p,0));
    o.position=exact_clip(o.world); return o;
}
@fragment fn fragment(o: Out) -> @location(0) vec4f {
    var i=1u; if o.world.x < -1.5 { i=0u; } else if o.world.x > 1.5 { i=2u; }
    let p=exact_globals.reads[i]*vec4f(o.world,1);
    let uv=vec2f(p.x*0.5+0.5,0.5-p.y*0.5);
    let at=vec2i(uv*256.0);
    var z=textureLoad(a,at,0);
    if i==1u { z=textureLoad(b,at,0); } else if i==2u { z=textureLoad(c,at,0); }
    let shade=select(0.8,0.2,z>p.z+0.0001); return vec4f(vec3f(shade),1);
}
"#,
        );
        let geometry = r.geometry(&FLAT, quad(0.5), None);
        let pipeline = Pipeline::new(Role::Color, "vertex", &FLAT)
            .fragment("fragment")
            .samples(0, "a", Sampled::Depth)
            .samples(1, "b", Sampled::Depth)
            .samples(2, "c", Sampled::Depth);
        self.0 = Some((r.pipeline(pipeline), geometry));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, _) in c.of::<common::yard::Ground>() {
            out.set(owner, 0, Draw::new(0));
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (p, g) = self.0.unwrap();
        pass.draw(Batch::new(p, g));
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn cascades(test: &str, fault: Option<RenderFault>) -> Check {
    use common::yard::*;
    use exact_game_core::math::{Pose, Quat, Vec3};
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let (mut sim, mut view) = (yard(), view(256, 256));
    prop(
        &mut sim,
        0,
        [0; 4],
        Pose {
            scale: Vec3::new(16.0, 16.0, 1.0),
            ..Pose::IDENTITY
        },
    );
    for x in [-5.0, 0.0, 5.0] {
        prop(
            &mut sim,
            1,
            [0; 4],
            Pose {
                translation: Vec3::new(x, 0.0, 2.0),
                scale: Vec3::new(1.0, 2.0, 1.0),
                ..Pose::IDENTITY
            },
        );
    }
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Cascades::default());
    r.add(Blockers::default());
    inject(&mut r, fault);
    advance(&mut r, &mut sim, &mut [&mut view], 2);
    let mut schedule = Vec::new();
    for (name, angle) in [("a", -45f32), ("b", 0.0), ("c", 45.0)] {
        let camera = Camera::new(
            Pose {
                rotation: Quat::from_axis_angle(Vec3::Y, angle.to_radians()),
                ..Pose::IDENTITY
            },
            Lens::orthographic(16.0),
        );
        schedule.push(
            ScheduledPass::depth_only()
                .target(PassTarget::Depth(name, [256, 256]))
                .camera(*ViewMath::of(&camera, [256, 256]).matrix()),
        );
    }
    schedule.push(ScheduledPass::color().reads(&["a", "b", "c"]));
    let read = draw(
        &mut device,
        r.frame_scheduled(&sim, &view, 1.0, target(0, 1), &schedule),
        0,
    )?;
    // By hand: blockers two units high shift +2, 0, -2 through the three cameras.
    // One unit is 16 pixels; edges may differ by two pixels from depth texel sampling.
    for (at, pixel) in read.iter().enumerate() {
        let x = (at % 256) as f32 + 0.5;
        let y = (at / 256) as f32 + 0.5;
        let inside = |margin: f32| {
            [-3.0, 0.0, 3.0].iter().any(|c| {
                (x - (128.0 + 16.0 * c)).abs() < 8.0 - margin && (y - 128.0).abs() < 16.0 - margin
            })
        };
        ensure!(
            !inside(2.0) || *pixel == SHADED,
            "three footprints: lit interior at {x},{y}"
        );
        ensure!(
            inside(-2.0) || *pixel == LIT,
            "three footprints: shaded exterior at {x},{y}"
        );
    }
    Ok(())
}
#[test]
fn three_cameras_supply_three_depth_footprints() {
    cascades("three_cameras_supply_three_depth_footprints", None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_shared_depth_is_refused_by_both_schedules() {
    for three in [true, false] {
        refused(
            targets("seeded_shared_depth", Some(RenderFault::SharedDepth), three),
            "target depth leaked or was discarded",
        );
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_third_camera_matrix_omission_is_refused() {
    refused(
        cascades("seeded_third_camera", Some(RenderFault::ReadsTwoMatrices)),
        "three footprints:",
    );
}
#[cfg(debug_assertions)]
#[test]
fn seeded_ignored_pass_names_are_refused() {
    let failed = std::panic::catch_unwind(|| {
        inversion(
            "seeded_ignored_pass_names",
            Some(RenderFault::PassNamesIgnored),
        )
    });
    match failed {
        Ok(check) => refused(check, "scene producers did not draw once"),
        Err(panic) => {
            let text = panic.downcast_ref::<String>().unwrap();
            assert!(text.contains("ScheduledPass::reads"), "{text}");
        }
    }
}
