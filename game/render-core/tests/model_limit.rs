//! Registration refuses before a model can lose bits in a draw record.
#![cfg(not(target_arch = "wasm32"))]
use crate::common;
use common::{device::*, *};
use exact_game_core::{
    data::refusal::{Argument, Refusal},
    math::{Pose, Vec3},
    *,
};
use exact_game_mesh::*;
use exact_game_render_core::Renderer;
use std::panic::{catch_unwind, AssertUnwindSafe};

struct Scene;
impl Game for Scene {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_mesh::list())
    }
    fn setup(w: &mut World, model: &u32) {
        w.spawn(Transform(Pose::IDENTITY));
        w.insert_resource(Chosen(*model));
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let model = ModelId(out.resource::<Chosen>(w).0);
            out.instance("model").look(Mesh {
                model,
                tint: [255; 4],
            });
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(4.0)));
    }
}
#[derive(Clone, Copy, PartialEq, Data)]
struct Chosen(u32);
components! { resources: [Chosen], }
fn model(parts: usize, colour: [u8; 4]) -> Model {
    Model {
        vertices: [[-1.0, -1.0], [1.0, -1.0], [0.0, 1.0]]
            .map(|p| Vertex {
                position: Vec3::new(p[0], p[1], 0.0),
                colour,
            })
            .into(),
        indices: vec![0, 1, 2],
        parts: vec![
            Part {
                indices: 0..3,
                pose: Pose::IDENTITY,
                tint: [255; 4]
            };
            parts
        ],
    }
}
fn limit_check(_seed: bool) {
    let mut meshes = Meshes::new();
    #[cfg(debug_assertions)]
    if _seed {
        meshes.inject(MeshFault::ModelLimitIgnored);
    }
    let triangle = model(1, [255; 4]);
    for id in 0..65_535 {
        assert_eq!(meshes.model(triangle.clone()), ModelId(id));
    }
    let last = meshes.model(model(1, [255, 0, 0, 255]));
    assert_eq!(last, ModelId(65_535));
    // Truncating this two-part model's id would name model zero, whose one-part
    // bounds cannot describe its second part.
    for rejected in [
        model(2, [255; 4]),
        Model {
            vertices: vec![],
            indices: vec![],
            parts: vec![],
        },
    ] {
        let result = catch_unwind(AssertUnwindSafe(|| meshes.model(rejected)));
        let refusal = result
            .expect_err("model 65536 must be refused at registration")
            .downcast::<Refusal>()
            .expect("the limit raises a typed refusal");
        assert_eq!(refusal.code, "E1200");
        assert_eq!(
            refusal.arguments,
            vec![Argument::Unsigned(65_536), Argument::Unsigned(65_536)]
        );
    }
    let mut r = Renderer::new(Default::default(), 1, 1);
    r.add(meshes);
    let mut sim = Sim::new::<Scene>(last.0, 1, Identity::default()).unwrap();
    let mut v = view(32, 32);
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    let report = r.report(&sim, &v, 1.0);
    assert_eq!(report.seen.len(), 1);
    assert_eq!(report.seen[0].record.words[1], 65_535 << 16);
    let mut gpu = open("model registration boundary").expect("a device for the pixel check");
    attach(&mut gpu, 0, [32, 32]).unwrap();
    let pixels = draw(&mut gpu, r.frame(&sim, &v, 1.0, target(0, 1)), 0).unwrap();
    assert_eq!(pixels[16 * 32 + 16], [255, 0, 0, 255]);
}
#[test]
fn the_last_model_draws_and_the_next_is_refused_before_mutation() {
    limit_check(false);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_missing_model_limit_is_refused() {
    assert!(catch_unwind(|| limit_check(true)).is_err());
}
