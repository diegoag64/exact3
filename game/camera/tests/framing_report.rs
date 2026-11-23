//! Unequal safe insets preserve planar framing through the renderer's look report.
use exact_game_camera::Frame;
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_render_core::*;

#[derive(Clone, PartialEq)]
struct Point;
#[derive(Clone, Copy, Default, Data)]
struct Case {
    perspective: bool,
    broken: bool,
}
components! { looks: [Point], resources: [Case], }
struct Scene;
impl Game for Scene {
    type Args = Case;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, case: &Case) {
        w.insert_resource(*case);
        for (x, y) in [(-2., -1.), (2., 1.)] {
            w.spawn((Transform(Pose {
                translation: Vec3::new(x, y, 0.),
                ..Pose::IDENTITY
            }),));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Case) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Transform>(w, |_, _, out| {
            out.look(Point);
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        let case = *w.resource::<Case>();
        v.rig(|| {
            let lens = if case.perspective {
                Lens::perspective(core::f32::consts::FRAC_PI_2, 0.1)
            } else {
                Lens::orthographic(10.)
            };
            let rig = Frame::new::<Transform>(lens).margin(0.1);
            #[cfg(debug_assertions)]
            if case.broken {
                return rig.seeded(exact_game_camera::CameraFault::FrameWholeView);
            }
            rig
        });
    }
}
#[derive(Default)]
struct Points {
    batch: Option<(PipelineId, GeometryId)>,
}
impl Producer for Points {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("points");
        r.look::<Point>();
        r.shader("@vertex fn point(@location(0) p:vec2f,@builtin(instance_index) i:u32)->@builtin(position) vec4f { return exact_clip(exact_world(exact_pose(exact_record(i).pose),vec3f(p,0.))); } @fragment fn colour()->@location(0) vec4f { return vec4f(1.); }");
        let layout = [VertexFormat::Float32x2];
        let bytes = [-0.01f32, -0.01, 0.01, -0.01, 0., 0.01]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let geometry = r.geometry(&layout, bytes, None);
        self.batch = Some((
            r.pipeline(Pipeline::new(Role::Color, "point", &layout).fragment("colour")),
            geometry,
        ));
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, point) in changes.of::<Point>() {
            if point.is_some() {
                out.set(owner, 0, Draw::new(0));
            } else {
                out.remove(owner, 0);
            }
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (pipeline, geometry) = self.batch.unwrap();
        pass.draw(Batch::new(pipeline, geometry));
    }
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        out.each(|posed| {
            let [x, y, depth] = view.project(posed.pose.translation)?;
            Some(Placed::new([x, y, x, y], depth))
        });
    }
}
fn check(broken: bool) {
    for perspective in [false, true] {
        let mut s = Sim::new::<Scene>(
            Case {
                perspective,
                broken,
            },
            1,
            Identity::default(),
        )
        .unwrap();
        let mut v = View::new(
            ViewId(0),
            Size {
                width: 800.,
                height: 600.,
            },
            1.,
        )
        .with_safe_area(Insets {
            left: 160.,
            right: 0.,
            top: 90.,
            bottom: 30.,
        });
        let mut r = Renderer::new(Default::default(), 1, 1);
        r.add(Points::default());
        r.advance(&mut s, &mut [&mut v], 0, &Settings::default());
        let report = r.report(&s, &v, 1.);
        assert_eq!(report.seen.len(), 2);
        // Planar projection into the inset rectangle, with Frame's 0.01% padding.
        for (seen, expected) in report
            .seen
            .iter()
            .zip([[224.0256, 457.9872], [735.9744, 202.0128]])
        {
            for (actual, expected) in seen.placed.rect[..2].iter().zip(expected) {
                assert!(
                    (actual - expected).abs() < 1.,
                    "safe framing stays within one pixel: {actual} vs {expected}"
                );
            }
        }
    }
}
#[test]
fn shifted_framing_preserves_planar_picture() {
    check(false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_whole_view_framing_is_refused_by_the_report() {
    check(false);
    let error = std::panic::catch_unwind(|| check(true)).expect_err("seed passed");
    assert!(error
        .downcast_ref::<String>()
        .unwrap()
        .contains("safe framing stays within one pixel"));
}
