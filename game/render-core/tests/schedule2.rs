//! Named targets, pass participation and three depth inputs, checked by pixels.
#![cfg(not(target_arch = "wasm32"))]
use crate::common;
use common::device::*;
use common::*;
use exact_game_2d::Sprite;
use exact_game_core::math::{Pose, Vec3};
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
    linear: bool,
    named: bool,
    read_only: bool,
    held: Option<([PipelineId; 3], GeometryId)>,
}
impl Producer for Paint {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("paint");
        r.look::<Sprite>();
        r.shader(PAINT);
        if self.linear {
            r.passes(&["color", "linear"]);
        } else if self.named {
            r.passes(&["scene", "zero", "one", "two"]);
        }
        let geometry = r.geometry(&FLAT, quad(1.0), None);
        let pipelines = [("near", "red"), ("far", "blue"), ("middle", "green")].map(|(v, f)| {
            let pipeline = Pipeline::new(Role::Color, v, &FLAT)
                .fragment(f)
                .depth_write(!self.read_only);
            r.pipeline(if self.linear {
                pipeline.linear()
            } else {
                pipeline
            })
        });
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
        let batch = Batch::new(pipelines[index], geometry);
        // A range shorter than a triangle emits no primitive.
        pass.draw(match pass.name() {
            "zero" => batch.range(0, 0),
            "one" => batch.range(0, 1),
            "two" => batch.range(0, 2),
            _ => batch,
        });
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
        linear: false,
        named: false,
        read_only: false,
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
        linear: false,
        named: true,
        read_only: false,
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

fn pending_frame(linear: bool) -> (Renderer, Sim, View) {
    let (mut sim, mut v) = (stage(1), view(64, 64));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Paint {
        linear,
        named: false,
        read_only: false,
        held: None,
    });
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    (r, sim, v)
}

#[test]
fn resolved_depth_is_refused_as_a_read_before_uploads() {
    let (mut r, sim, v) = pending_frame(false);
    let depth = PassTarget::Depth("d", [64, 64]);
    let valid = [
        ScheduledPass::depth_only().target(depth),
        ScheduledPass::color().depth_from(depth),
    ];
    let bad = [valid[0], valid[1].reads(&["d"])];
    let before = r.counters();
    let message = super::round3::refusal(|| {
        r.frame_scheduled(&sim, &v, 1.0, target(0, 1), &bad);
    })
    .unwrap();
    assert!(
        message.contains("pass `color` reads `d` and draws into it"),
        "{message}"
    );
    assert_eq!(r.counters(), before);
    let (mut control, baseline, baseline_view) = pending_frame(false);
    let expected = control.frame_scheduled(&baseline, &baseline_view, 1.0, target(0, 1), &valid);
    let retry = r.frame_scheduled(&sim, &v, 1.0, target(0, 1), &valid);
    assert_eq!(retry.commands, expected.commands);
    assert_eq!(retry.bytes, expected.bytes);
}

#[test]
fn a_fixed_frame_refuses_linear_pipelines_before_uploads() {
    let (mut r, sim, v) = pending_frame(true);
    let before = r.counters();
    let message = super::round3::refusal(|| {
        r.frame(&sim, &v, 1.0, target(0, 1));
    })
    .unwrap();
    assert!(
        message.contains("producer `paint` declares a pipeline for the wrong target")
            && message.contains("Pipeline::linear"),
        "{message}"
    );
    assert_eq!(r.counters(), before);
    let valid = [
        ScheduledPass::color()
            .named("linear")
            .target(PassTarget::Linear("scene", [64, 64])),
        ScheduledPass::color().named("finish"),
    ];
    let (mut control, baseline, baseline_view) = pending_frame(true);
    let expected = control.frame_scheduled(&baseline, &baseline_view, 1.0, target(0, 1), &valid);
    let retry = r.frame_scheduled(&sim, &v, 1.0, target(0, 1), &valid);
    assert_eq!(retry.commands, expected.commands);
    assert_eq!(retry.bytes, expected.bytes);
}

#[test]
fn depth_read_uses_the_camera_of_the_last_writer_to_the_attachment() {
    let (_, _, v) = pending_frame(false);
    let a = PassTarget::Depth("a", [64, 64]);
    let b = PassTarget::Depth("b", [64, 64]);
    let first = *ViewMath::of(v.camera().unwrap().0, [64, 64]).matrix();
    let camera_b = Camera::new(
        Pose {
            translation: Vec3::X,
            ..Pose::IDENTITY
        },
        Lens::orthographic(8.0),
    );
    let second = *ViewMath::of(&camera_b, [64, 64]).matrix();
    assert_ne!(first, second);
    let colour = ScheduledPass::color().target(PassTarget::Color("colour", [64, 64]));
    for (writer, writes, partial) in [
        (ScheduledPass::depth_only().target(b), false, None),
        (colour, true, None),
        (colour, false, None),
        (colour, true, Some("zero")),
        (colour, true, Some("one")),
        (colour, true, Some("two")),
        (
            ScheduledPass::color().target(PassTarget::Linear("linear", [64, 64])),
            true,
            None,
        ),
    ] {
        let (mut sim, mut v) = (stage(1), view(64, 64));
        let mut r = Renderer::new(Capabilities::default(), 1, 1);
        r.add(Paint {
            linear: matches!(writer.target, PassTarget::Linear(..)),
            named: true,
            read_only: !writes,
            held: None,
        });
        advance(&mut r, &mut sim, &mut [&mut v], 0);
        let reads: &'static [&'static str] = match writer.target {
            PassTarget::Color(..) => &["a", "colour"],
            PassTarget::Linear(..) => &["a", "linear"],
            _ => &["a"],
        };
        let passes = [
            ScheduledPass::depth_only().target(a).camera(first),
            writer
                .named(if let Some(partial) = partial {
                    partial
                } else if matches!(writer.target, PassTarget::Linear(..)) {
                    "linear"
                } else {
                    "scene"
                })
                .clear(writer.clear_color, false)
                .depth_from(a)
                .camera(second),
            ScheduledPass::color().named("finish").reads(reads),
        ];
        let frame = r.frame_scheduled(&sim, &v, 1.0, target(0, 1), &passes);
        if writer.role == Role::Color {
            assert!(frame.commands.iter().any(|cmd| {
                matches!(cmd, Command::CreateRenderPipeline(_, pipeline)
                    if pipeline.depth.as_ref().is_some_and(|depth| depth.write == writes))
            }));
            assert!(frame
                .commands
                .iter()
                .skip_while(|cmd| !matches!(cmd, Command::BeginRenderPass(pass) if pass.pass == 1))
                .take_while(|cmd| !matches!(cmd, Command::EndRenderPass))
                .any(|cmd| matches!(cmd, Command::Draw(vertices, instances)
                    if (vertices.end - vertices.start < 3) == partial.is_some()
                        && instances.start < instances.end)));
        }
        let reader = frame.commands.iter().position(|cmd| {
            matches!(cmd, Command::BeginRenderPass(pass) if pass.pass == 2 && pass.reads.len() == reads.len())
        }).unwrap();
        let globals = frame.commands[..reader]
            .iter()
            .rev()
            .find_map(|cmd| match cmd {
                Command::WriteBuffer { bytes, .. } => {
                    Some(exact_gpu_device::arena(&frame, *bytes).unwrap())
                }
                _ => None,
            })
            .unwrap();
        let sampled_matrix: Vec<_> = second.into_iter().flat_map(f32::to_le_bytes).collect();
        // The view matrix and four scalar globals precede the sampled matrix.
        let depth_matrix: Vec<_> = (if writes && partial.is_none() {
            second
        } else {
            first
        })
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
        assert_eq!(
            &globals[80..144],
            depth_matrix,
            "{writer:?}, writes={writes}, partial={partial:?}"
        );
        if reads.len() == 2 {
            assert_eq!(&globals[144..208], sampled_matrix, "{writer:?}");
        }
    }
}

#[test]
fn retiring_a_view_destroys_its_named_sampler_inputs_and_msaa_attachments() {
    use exact_gpu_device::{Kind, SampleCount};

    let (mut sim, mut v) = (stage(1), view(64, 64));
    direct(&mut sim, 0, |actor| actor.lit = 1);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Invert::default());
    r.msaa(SampleCount::Four);
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    let destination = target(0, 1);
    let frame = r.frame_scheduled(
        &sim,
        &v,
        1.0,
        destination.clone(),
        &[
            ScheduledPass::color().target(PassTarget::Color("scene", [32, 32])),
            ScheduledPass::color().named("view").reads(&["scene"]),
        ],
    );
    let resources: Vec<_> = frame
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::CreateTexture(texture, _) => Some((Kind::Texture, texture.index)),
            Command::CreateTextureView(view, _) => Some((Kind::TextureView, view.index)),
            Command::SetBindGroup(INPUT_GROUP, group) => Some((Kind::BindGroup, group.index)),
            _ => None,
        })
        .collect();
    assert!(resources.iter().any(|(kind, _)| *kind == Kind::BindGroup));
    assert!(frame.commands.iter().any(|command| matches!(command,
        Command::CreateTexture(_, desc) if desc.samples == SampleCount::Four)));
    let retired = r.retire_view_target(destination, v.id());
    r.forget(v.id());
    for (kind, index) in resources {
        assert_eq!(
            retired
                .commands
                .iter()
                .filter(|command| matches!(command,
            Command::Destroy(found, handle) if (*found, handle.index) == (kind, index)))
                .count(),
            1,
            "view resource {kind:?} {index} must be destroyed once"
        );
    }
    if let Some(mut gpu) =
        open("retiring_a_view_destroys_its_named_sampler_inputs_and_msaa_attachments")
    {
        attach(&mut gpu, 0, [64, 64]).unwrap();
        submit(&mut gpu, &frame).unwrap();
        submit(&mut gpu, &retired).unwrap();
    }
}

/// Device resources alive after each of `n` fresh views draws a named target,
/// is retired and is forgotten, with no post producer.
fn fresh_view_residue(n: u32, final_retirement: bool) -> Vec<i64> {
    use exact_gpu_device::SampleCount;

    let mut sim = stage(1);
    direct(&mut sim, 0, |actor| actor.lit = 1);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Invert::default());
    r.msaa(SampleCount::Four);
    let passes = [
        ScheduledPass::color().target(PassTarget::Color("scene", [32, 32])),
        ScheduledPass::color().named("view").reads(&["scene"]),
    ];
    let mut gpu = final_retirement
        .then(|| open("final_retirement_releases_each_fresh_views_named_targets"))
        .flatten();
    if let Some(gpu) = &mut gpu {
        for id in 0..n {
            attach(gpu, id, [64, 64]).unwrap();
        }
    }
    let (mut live, mut residue) = (0i64, Vec::new());
    for id in 0..n {
        let mut v = View::new(
            ViewId(id),
            Size {
                width: 64.0,
                height: 64.0,
            },
            1.0,
        );
        advance(&mut r, &mut sim, &mut [&mut v], 0);
        let destination = target(id, 1);
        let frame = r.frame_scheduled(&sim, &v, 1.0, destination.clone(), &passes);
        let retired = if final_retirement {
            r.retire_view_target(destination, v.id())
        } else {
            r.retire(destination)
        };
        r.forget(v.id());
        for command in frame.commands.iter().chain(&retired.commands) {
            live += match command {
                Command::Destroy(..) => -1,
                command if exact_gpu_device::create_key(command).is_some() => 1,
                _ => 0,
            };
        }
        if let Some(gpu) = &mut gpu {
            submit(gpu, &frame).unwrap();
            submit(gpu, &retired).unwrap();
        }
        residue.push(live);
    }
    residue
}

#[test]
fn final_retirement_releases_each_fresh_views_named_targets() {
    for n in [8, 64] {
        let residue = fresh_view_residue(n, true);
        eprintln!("{n} fresh views: {:?} live", &residue[..3]);
        assert!(
            residue.iter().all(|live| *live == residue[0]),
            "{n} fresh views left {residue:?} resources"
        );
    }
}

#[test]
fn seeded_a_retirement_that_keeps_named_targets_is_refused() {
    let residue = fresh_view_residue(8, false);
    assert!(
        residue.windows(2).all(|pair| pair[1] > pair[0]),
        "retiring only the target must leave each view's named resources: {residue:?}"
    );
}

/// Device resources alive after a long-lived view draws, then after each of `n`
/// fresh views of its size draws a linear target of that size through
/// multisampling, is retired and is forgotten.
fn linear_view_residue(n: u32, fault: Option<RenderFault>) -> (i64, Vec<i64>) {
    use exact_gpu_device::SampleCount;

    let live = |frame: &Frame| -> i64 {
        frame
            .commands
            .iter()
            .map(|command| match command {
                Command::Destroy(..) => -1,
                command if exact_gpu_device::create_key(command).is_some() => 1,
                _ => 0,
            })
            .sum()
    };
    let size = Size {
        width: 64.0,
        height: 64.0,
    };
    let mut sim = stage(1);
    direct(&mut sim, 0, |actor| actor.lit = 1);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Invert::default());
    r.msaa(SampleCount::Four);
    #[cfg(debug_assertions)]
    if let Some(fault) = fault {
        r.inject(fault);
    }
    #[cfg(not(debug_assertions))]
    let _ = fault;
    let mut kept = View::new(ViewId(n), size, 1.0);
    advance(&mut r, &mut sim, &mut [&mut kept], 0);
    let baseline = live(&r.frame(&sim, &kept, 1.0, target(n, 1)));
    let passes = [
        ScheduledPass::color().target(PassTarget::Linear("scene", [64, 64])),
        ScheduledPass::color().named("view").reads(&["scene"]),
    ];
    let (mut now, mut residue) = (baseline, Vec::new());
    for id in 0..n {
        let mut v = View::new(ViewId(id), size, 1.0);
        advance(&mut r, &mut sim, &mut [&mut kept, &mut v], 0);
        let destination = target(id, 1);
        let frame = r.frame_scheduled(&sim, &v, 1.0, destination.clone(), &passes);
        let linear = exact_gpu_device::Format::Rgba16Float;
        assert!(
            id > 0
                || frame.commands.iter().any(|command| matches!(command,
                    Command::CreateTexture(_, desc)
                        if desc.samples == SampleCount::Four && desc.format == linear)),
            "the first fresh view draws its linear target through multisampling"
        );
        let retired = r.retire_view_target(destination, v.id());
        r.forget(v.id());
        now += live(&frame) + live(&retired);
        residue.push(now);
    }
    (baseline, residue)
}

#[test]
fn final_retirement_releases_a_multisampled_format_only_the_view_used() {
    for n in [8, 64] {
        let (baseline, residue) = linear_view_residue(n, None);
        eprintln!(
            "{n} fresh views beside a kept one: {baseline} then {:?} live",
            &residue[..3]
        );
        assert!(
            residue.iter().all(|live| *live == baseline),
            "{n} fresh views left {residue:?} resources over {baseline}"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_multisampled_format_kept_by_its_size_is_refused() {
    let (baseline, residue) = linear_view_residue(8, Some(RenderFault::MsaaKeptBySize));
    assert!(
        residue.iter().all(|live| *live > baseline),
        "a format kept while its size is used must stay live: {residue:?} over {baseline}"
    );
}

/// The formats of the multisampled textures view B made that its retirement left
/// live. Beside B, a view A of the same size draws single-sampled: a depth
/// prepass, then a colour pass that loads that depth. With `resized`, B's target
/// is replaced by a smaller one, which B then draws; else B retires for good.
/// A draws again after.
fn multisampled_left_by_retirement(
    fault: Option<RenderFault>,
    resized: bool,
) -> Vec<exact_gpu_device::Format> {
    use exact_gpu_device::{Kind, SampleCount};

    let four = |command: &Command| match command {
        Command::CreateTexture(texture, desc) if desc.samples == SampleCount::Four => {
            Some(((texture.index, texture.generation), desc.format))
        }
        _ => None,
    };
    let size = Size {
        width: 64.0,
        height: 64.0,
    };
    let mut sim = stage(1);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Paint {
        linear: false,
        named: false,
        read_only: false,
        held: None,
    });
    r.msaa(SampleCount::Four);
    inject(&mut r, fault);
    let (mut a, mut b) = (
        View::new(ViewId(0), size, 1.0),
        View::new(ViewId(1), size, 1.0),
    );
    advance(&mut r, &mut sim, &mut [&mut a, &mut b], 0);
    let single = [
        ScheduledPass::depth_only(),
        ScheduledPass::color().clear(Some([0.0, 0.0, 0.0, 1.0]), false),
    ];
    let drawn = r.frame_scheduled(&sim, &a, 1.0, target(0, 1), &single);
    assert!(
        drawn.commands.iter().all(|c| four(c).is_none()),
        "A draws single-sampled"
    );
    let drawn = r.frame_scheduled(&sim, &b, 1.0, target(1, 1), &[ScheduledPass::color()]);
    let made: Vec<_> = drawn.commands.iter().filter_map(four).collect();
    assert!(
        made.len() == 2
            && made
                .iter()
                .any(|(_, f)| *f == exact_gpu_device::Format::Depth32Float),
        "B draws colour and depth multisampled: {made:?}"
    );
    let retired = if resized {
        let retired = r.retire_resized_view_target(target(1, 1), b.id());
        let smaller = Size {
            width: 32.0,
            height: 32.0,
        };
        b = View::new(ViewId(1), smaller, 1.0);
        advance(&mut r, &mut sim, &mut [&mut a, &mut b], 0);
        let drawn = r.frame_scheduled(&sim, &b, 1.0, target(1, 2), &[ScheduledPass::color()]);
        let remade = drawn.commands.iter().filter_map(four).count();
        assert_eq!(remade, 2, "B draws its smaller target multisampled");
        retired
    } else {
        let retired = r.retire_view_target(target(1, 1), b.id());
        r.forget(b.id());
        retired
    };
    let destroyed = |texture: (u32, u32)| {
        retired.commands.iter().any(|c| {
            matches!(c, Command::Destroy(Kind::Texture, h) if (h.index, h.generation) == texture)
        })
    };
    let drawn = r.frame_scheduled(&sim, &a, 1.0, target(0, 1), &single);
    assert!(
        drawn.commands.iter().all(|c| four(c).is_none()),
        "A still draws single-sampled"
    );
    made.into_iter()
        .filter(|(texture, _)| !destroyed(*texture))
        .map(|(_, format)| format)
        .collect()
}

#[test]
fn retiring_a_multisampled_view_releases_its_colour_and_depth_beside_a_single_sampled_one() {
    for resized in [false, true] {
        let left = multisampled_left_by_retirement(None, resized);
        assert!(
            left.is_empty(),
            "B's retirement (resized {resized}) left multisampled {left:?} live"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_multisampled_attachments_kept_after_their_last_view_are_refused() {
    use exact_gpu_device::Format::{Depth32Float, Rgba8Unorm};
    for resized in [false, true] {
        let kept = multisampled_left_by_retirement(Some(RenderFault::MsaaKeptBySize), resized);
        assert_eq!(
            kept,
            [Rgba8Unorm, Depth32Float],
            "kept by size, resized {resized}"
        );
        let kept = multisampled_left_by_retirement(Some(RenderFault::MsaaDepthKept), resized);
        assert_eq!(kept, [Depth32Float], "depth kept, resized {resized}");
    }
}

/// Whether replacing a live 2048 view's 4x linear target `scene` by a 1024 one
/// destroys the 2048 multisampled linear colour, and whether it destroys the
/// presentation's multisampled colour. With `glow`, the view also keeps a
/// linear target `glow` of that size.
fn replaced_scene_destroys(fault: Option<RenderFault>, glow: Option<u32>) -> [bool; 2] {
    use exact_gpu_device::{Format, Kind, SampleCount};

    let four = |frame: &Frame, format: Format| -> Vec<(u32, u32)> {
        let made = frame.commands.iter().filter_map(|command| match command {
            Command::CreateTexture(texture, desc)
                if desc.samples == SampleCount::Four
                    && desc.format == format
                    && desc.size.width == 2048 =>
            {
                Some((texture.index, texture.generation))
            }
            _ => None,
        });
        made.collect()
    };
    let size = Size {
        width: 2048.0,
        height: 2048.0,
    };
    let mut sim = stage(1);
    direct(&mut sim, 0, |actor| actor.lit = 1);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Invert::default());
    r.msaa(SampleCount::Four);
    inject(&mut r, fault);
    let mut v = View::new(ViewId(0), size, 1.0);
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    let passes = |scene: u32| {
        let mut passes =
            vec![ScheduledPass::color().target(PassTarget::Linear("scene", [scene; 2]))];
        if let Some(glow) = glow {
            passes.push(ScheduledPass::color().target(PassTarget::Linear("glow", [glow; 2])));
        }
        passes.push(ScheduledPass::color().named("view").reads(&["scene"]));
        passes
    };
    let first = r.frame_scheduled(&sim, &v, 1.0, target(0, 1), &passes(2048));
    let (linear, presented) = (
        four(&first, Format::Rgba16Float),
        four(&first, Format::Rgba8Unorm),
    );
    assert!(
        linear.len() == 1 && presented.len() == 1,
        "the view draws its linear target and its presentation multisampled at 2048: \
         {linear:?} {presented:?}"
    );
    let replaced = r.frame_scheduled(&sim, &v, 1.0, target(0, 1), &passes(1024));
    let destroyed = |texture: (u32, u32)| {
        replaced.commands.iter().any(|c| {
            matches!(c, Command::Destroy(Kind::Texture, h) if (h.index, h.generation) == texture)
        })
    };
    [destroyed(linear[0]), destroyed(presented[0])]
}

#[test]
fn replacing_the_last_named_target_of_a_size_and_format_releases_its_multisampled_colour() {
    assert_eq!(
        replaced_scene_destroys(None, None),
        [true, false],
        "the 2048 linear colour goes; the presentation's stays"
    );
    assert_eq!(
        replaced_scene_destroys(None, Some(1024)),
        [true, false],
        "the 2048 linear colour goes though the view already holds the 1024 one"
    );
    assert_eq!(
        replaced_scene_destroys(None, Some(2048)),
        [false, false],
        "a kept 2048 linear target keeps its multisampled colour"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_view_keeping_a_replaced_targets_multisampled_colour_is_refused() {
    for glow in [None, Some(1024)] {
        assert_eq!(
            replaced_scene_destroys(Some(RenderFault::MsaaKeptBySize), glow),
            [false, false],
            "the seed strands the 2048 linear colour, glow {glow:?}"
        );
    }
}

/// Multisampled attachments and acquisitions examined over 8 frames of the last
/// of `n` same-sized views, after each drew through the same multisampled
/// colour and depth.
#[cfg(debug_assertions)]
fn multisampled_frame_visits(n: u32, fault: Option<RenderFault>) -> u64 {
    let size = Size {
        width: 64.0,
        height: 64.0,
    };
    let mut sim = stage(1);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Paint {
        linear: false,
        named: false,
        read_only: false,
        held: None,
    });
    r.msaa(exact_gpu_device::SampleCount::Four);
    inject(&mut r, fault);
    let mut views: Vec<View> = (0..n).map(|id| View::new(ViewId(id), size, 1.0)).collect();
    let mut seated: Vec<&mut View> = views.iter_mut().collect();
    advance(&mut r, &mut sim, &mut seated, 0);
    let colour = [ScheduledPass::color()];
    for v in &views {
        r.frame_scheduled(&sim, v, 1.0, target(v.id().0, 1), &colour);
    }
    let (last, before) = (&views[n as usize - 1], r.msaa_visits());
    for _ in 0..8 {
        r.frame_scheduled(&sim, last, 1.0, target(n - 1, 1), &colour);
    }
    r.msaa_visits() - before
}

/// The bound: each frame acquires colour and depth, and each looks through at
/// most the size's two formats and the view's own two acquisitions.
#[cfg(debug_assertions)]
const MSAA_FRAME_VISITS: u64 = 8 * 2 * (2 + 2);

#[cfg(debug_assertions)]
#[test]
fn a_multisampled_frame_examines_its_own_acquisitions_whatever_the_views() {
    for n in [8, 64] {
        let visits = multisampled_frame_visits(n, None);
        eprintln!("{n} views: {visits} multisampled visits in 8 frames of one");
        assert!(
            visits <= MSAA_FRAME_VISITS,
            "{n} views: {visits} visits in 8 frames"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_search_of_every_views_acquisitions_is_refused() {
    for n in [8, 64] {
        let visits = multisampled_frame_visits(n, Some(RenderFault::MsaaScansViews));
        eprintln!("{n} views, seeded: {visits} visits");
        assert!(visits > MSAA_FRAME_VISITS, "{n} views: {visits} visits");
    }
}

#[test]
fn a_nonfinite_clear_refuses_before_uploads() {
    let (mut r, sim, v) = pending_frame(false);
    let valid = [ScheduledPass::color()];
    let before = r.counters();
    for (component, invalid) in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN]
        .into_iter()
        .enumerate()
    {
        let mut colour = valid[0].clear_color.unwrap();
        colour[component] = invalid;
        let message = super::round3::refusal(|| {
            r.frame_scheduled(
                &sim,
                &v,
                1.0,
                target(0, 1),
                &[valid[0].clear(Some(colour), true)],
            );
        })
        .expect("a nonfinite clear must be refused by frame planning");
        assert!(
            message.contains("pass `color`") && message.contains("finite"),
            "{message}"
        );
        assert_eq!(r.counters(), before);
    }
    let (mut control, baseline, baseline_view) = pending_frame(false);
    let expected = control.frame_scheduled(&baseline, &baseline_view, 1.0, target(0, 1), &valid);
    let retry = r.frame_scheduled(&sim, &v, 1.0, target(0, 1), &valid);
    assert_eq!(r.counters(), control.counters());
    assert_eq!(retry.commands, expected.commands);
    assert_eq!(retry.bytes, expected.bytes);
}

#[test]
fn an_aliased_depth_pass_can_read_its_unbound_target() {
    let (mut renderer, sim, view) = pending_frame(false);
    let a = PassTarget::Depth("a", [64, 64]);
    let b = PassTarget::Depth("b", [64, 64]);
    let passes = [
        ScheduledPass::depth_only().target(a),
        ScheduledPass::depth_only().target(b),
        ScheduledPass::depth_only()
            .target(b)
            .depth_from(a)
            .reads(&["b"]),
    ];
    let frame = renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &passes);
    let passes: Vec<_> = frame
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::BeginRenderPass(pass) => Some(pass),
            _ => None,
        })
        .collect();
    assert!(passes[2].colors.is_empty());
    assert_eq!(
        passes[2].depth.as_ref().unwrap().view,
        passes[0].depth.as_ref().unwrap().view
    );
    let b_view = passes[1].depth.as_ref().unwrap().view;
    let b_texture = frame
        .commands
        .iter()
        .find_map(|command| match command {
            Command::CreateTextureView(view, texture) if *view == b_view => Some(*texture),
            _ => None,
        })
        .unwrap();
    assert_eq!(passes[2].reads, [b_texture]);
}

#[test]
fn an_empty_colour_reopen_keeps_the_camera_sampling_its_pixels() {
    let (mut sim, mut v) = (stage(1), view(64, 64));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Paint {
        linear: false,
        named: true,
        read_only: false,
        held: None,
    });
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    let first = *ViewMath::of(v.camera().unwrap().0, [64, 64]).matrix();
    let mut second = first;
    second[12] += 1.0;
    let writer = ScheduledPass::color()
        .named("scene")
        .target(PassTarget::Color("scene", [64, 64]));
    let reader = ScheduledPass::color().named("sampler").reads(&["scene"]);
    for (name, clear, expected) in [
        ("reopen", None, first),
        ("reopen", writer.clear_color, second),
        ("scene", None, second),
        ("one", None, first),
        ("two", None, first),
    ] {
        let passes = [
            writer.camera(first),
            writer.named(name).camera(second).clear(clear, false),
            reader,
        ];
        let frame = r.frame_scheduled(&sim, &v, 1.0, target(0, 1), &passes);
        let reopen = frame.commands.iter().skip_while(
            |command| !matches!(command, Command::BeginRenderPass(pass) if pass.pass == 1),
        );
        let drew = reopen
            .take_while(|command| !matches!(command, Command::EndRenderPass))
            .any(|command| {
                matches!(command, Command::Draw(vertices, _) if vertices.end - vertices.start >= 3)
                    || matches!(command, Command::DrawIndexed(..))
            });
        assert_eq!(drew, clear.is_none() && expected == second, "{name}");
        let before_sampler = frame
            .commands
            .iter()
            .position(|command| matches!(command, Command::BeginRenderPass(pass) if pass.pass == 2))
            .unwrap();
        let globals = frame.commands[..before_sampler]
            .iter()
            .rev()
            .find_map(|command| match command {
                Command::WriteBuffer { bytes, .. } => {
                    Some(exact_gpu_device::arena(&frame, *bytes).unwrap())
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(
            globals[80..144],
            expected.map(f32::to_le_bytes).as_flattened()[..],
            "{name}"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn redrawing_one_named_target_does_not_visit_its_peers() {
    use exact_game_core::data::IndexFault;
    use exact_gpu_device::{Command, SampleCount};

    for n in [8, 64] {
        for samples in [SampleCount::One, SampleCount::Four] {
            let (mut sim, mut r) = (stage(1), Renderer::new(Capabilities::default(), 1, 1));
            direct(&mut sim, 0, |actor| actor.lit = 1);
            r.msaa(samples);
            r.add(Invert::default());
            let mut views: Vec<_> = (0..n)
                .map(|id| {
                    View::new(
                        ViewId(id),
                        Size {
                            width: 64.0,
                            height: 64.0,
                        },
                        1.0,
                    )
                })
                .collect();
            advance(
                &mut r,
                &mut sim,
                &mut views.iter_mut().collect::<Vec<_>>(),
                0,
            );
            let passes = [
                ScheduledPass::color().target(PassTarget::Color("scene", [64, 64])),
                ScheduledPass::color().named("view").reads(&["scene"]),
            ];
            for (id, view) in (0..n).zip(&views) {
                r.frame_scheduled(&sim, view, 1.0, target(id, 1), &passes);
            }
            // Attachment, sampled texture, and the warmed input group's texture.
            // Each of the three operations gets at most seven owner comparisons.
            // Preparing and binding the group each gets its own seven.
            let check = |r: &mut Renderer| {
                let before = r.counters();
                assert_eq!(before.named_targets_made, u64::from(n));
                let start = std::time::Instant::now();
                let view = views.last().unwrap();
                let frame = r.frame_scheduled(&sim, view, 1.0, target(n - 1, 1), &passes);
                let after = r.counters();
                let named = after.named_targets_visited - before.named_targets_visited;
                let [lookup, bind] = std::array::from_fn(|i| {
                    after.sampling_group_comparisons[i] - before.sampling_group_comparisons[i]
                });
                assert_eq!(after.named_targets_made, before.named_targets_made);
                assert!(frame
                    .commands
                    .iter()
                    .any(|cmd| matches!(cmd, Command::SetBindGroup(INPUT_GROUP, _))));
                eprintln!(
                    "{n} views, {samples:?}: {named} named, {lookup} sampling lookup, {bind} sampling bind, {:?}",
                    start.elapsed()
                );
                (named, lookup, bind)
            };
            let within = |(named, lookup, bind)| {
                (3..=21).contains(&named) && (1..=7).contains(&lookup) && (1..=7).contains(&bind)
            };
            let normal = check(&mut r);
            assert!(within(normal));
            r.seed_named_target_lookup(IndexFault::Linear);
            let named_seed = check(&mut r);
            assert_eq!(named_seed, (3 * u64::from(n), normal.1, normal.2));
            assert!(!within(named_seed));
            r.seed_named_target_lookup(IndexFault::None);
            r.seed_sampling_group_lookup(IndexFault::Linear);
            let sampling_seed = check(&mut r);
            assert_eq!(sampling_seed, (normal.0, u64::from(n), u64::from(n)));
            assert!(!within(sampling_seed));
        }
    }
}
