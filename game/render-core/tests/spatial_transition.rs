#![cfg(not(target_arch = "wasm32"))]
use crate::common::{self, *};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_render_core::*;

#[derive(Clone, PartialEq)]
struct Bound;
components! { saved: [], looks: [Bound] }

struct Transition<const INSTANCE: bool, const FLIP: bool>;
impl<const INSTANCE: bool, const FLIP: bool> Game for Transition<INSTANCE, FLIP> {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(common::list())
            .list(list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Transform(at(if FLIP { 0. } else { 64. }, 0.)));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        if w.tick().0 == 1 {
            w.query::<&mut Transform>().for_each(|mut t| {
                t.0 = Pose::IDENTITY;
                if FLIP {
                    t.0.scale.x = -1.;
                }
            });
        }
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each_always::<Transform>(w, |_, t, out| {
            let bound = FLIP || w.tick().0 >= 1;
            if INSTANCE {
                let instance = out.instance("quad").look(Ring).look(Place(t.0));
                if bound {
                    instance.look(Bound);
                }
            } else {
                out.look(Ring);
                if bound {
                    out.look(Bound);
                }
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(
            at(if FLIP { 16. } else { 0. }, 0.),
            Lens::orthographic(4.),
        ));
    }
}

#[derive(Default)]
struct Quad {
    flip: bool,
    batch: Option<(GeometryId, PipelineId, BoundId)>,
}
impl Producer for Quad {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("quad");
        r.look::<Ring>();
        r.look::<Bound>();
        r.shader(r#"
@vertex fn vertex(@location(0) xy: vec2f, @builtin(instance_index) i: u32) -> @builtin(position) vec4f {
    return exact_clip(exact_world(exact_pose(exact_record(i).pose), vec3f(xy, 0.0)));
}
@fragment fn pixel() -> @location(0) vec4f { return vec4f(1.0, 0.0, 1.0, 1.0); }
"#);
        let x = if self.flip { 16. } else { 0. };
        let layout = [VertexFormat::Float32x2];
        let vertices = QUAD
            .into_iter()
            .flat_map(|[u, v]| [x + 0.5 * u, 0.5 * v])
            .flat_map(f32::to_le_bytes)
            .collect();
        r.spatial_cull(if self.flip { 1. } else { 16. });
        self.batch = Some((
            r.geometry(&layout, vertices, None),
            r.pipeline(Pipeline::new(Role::Color, "vertex", &layout).fragment("pixel")),
            r.bound(Vec3::new(x - 0.5, -0.5, 0.), Vec3::new(x + 0.5, 0.5, 0.)),
        ));
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, _) in changes.of::<Ring>() {
            out.set(owner, 0, Draw::new(0));
        }
        for (owner, _) in changes.of::<Bound>() {
            out.bound_part(owner, 0, Some(self.batch.unwrap().2));
        }
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (g, p, _) = self.batch.unwrap();
        pass.draw(Batch::new(p, g));
    }
}

fn pixels<G: Game<Args = ()>>(producer: impl Producer, phase: f32) -> Check {
    let Some(mut gpu) = device::open("bound transition") else {
        return Ok(());
    };
    device::attach(&mut gpu, 0, [64, 64])?;
    let mut r = Renderer::new(Default::default(), 1, 1);
    r.add(producer);
    let mut sim = Sim::new::<G>((), 1, Identity::default()).unwrap();
    let mut view = view(64, 64);
    for ticks in [0, 1, 1] {
        advance(&mut r, &mut sim, &mut [&mut view], ticks);
    }
    let clipped = device::draw(&mut gpu, r.frame(&sim, &view, phase, target(0, 1)), 0)?;
    r.keep_all(true);
    let kept = device::draw(&mut gpu, r.frame(&sim, &view, phase, target(0, 1)), 0)?;
    ensure!(kept.contains(&MAGENTA), "keep_all must draw the quad");
    ensure!(clipped == kept, "the fitted box lost a visible quad");
    Ok(())
}
#[test]
fn late_entity_bound_reaches_the_origin() {
    pixels::<Transition<false, false>>(Quad::default(), 1.).unwrap();
}
#[test]
fn late_instance_bound_reaches_the_origin() {
    pixels::<Transition<true, false>>(Quad::default(), 1.).unwrap();
}
#[test]
fn overflow_flip_keeps_the_previous_scale() {
    pixels::<Transition<false, true>>(
        Quad {
            flip: true,
            ..Default::default()
        },
        0.,
    )
    .unwrap();
}

struct Recycled;
impl Game for Recycled {
    type Args = ();
    fn registration() -> Registration {
        Transition::<true, false>::registration()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            if w.tick().0 == 0 {
                out.instance("old").look(Ring).look(Place(at(64., 0.)));
            } else {
                let replacement = out.instance("new").look(Bound);
                if w.tick().0 >= 2 {
                    replacement.look(Place(at(64., 0.)));
                }
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(at(64., 0.), Lens::orthographic(4.)));
    }
}

#[derive(Default)]
struct ArrivingQuad {
    quad: Quad,
    pending: Option<Owner>,
    released: Option<u32>,
}

impl Producer for ArrivingQuad {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.quad.register(r);
        r.pending_pictures();
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, ring) in changes.of::<Ring>() {
            if ring.is_some() {
                out.set(owner, 0, Draw::new(0));
            } else {
                self.released = Some(out.remove(owner, 0).unwrap().pose);
            }
        }
        for (owner, _) in changes.of::<Bound>() {
            self.pending = Some(owner.clone());
            out.wait_for_ready(&std::rc::Rc::new(()), || true);
        }
        if changes.arrival() {
            let owner = self.pending.take().unwrap();
            out.set(&owner, 0, Draw::new(0));
            assert_eq!(Some(out.record(&owner, 0).unwrap().pose), self.released);
            out.bound_part(&owner, 0, Some(self.quad.batch.unwrap().2));
        }
    }
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.quad.draw(role, pass);
    }
}

#[test]
fn recycled_instance_bound_follows_its_first_place() {
    pixels::<Recycled>(ArrivingQuad::default(), 1.).unwrap();
}
