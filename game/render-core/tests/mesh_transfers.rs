#![cfg(not(target_arch = "wasm32"))]
use crate::common;
use common::{device::*, *};
use exact_game_core::{
    math::{Pose, Vec3},
    *,
};
use exact_game_mesh::*;
use exact_game_render_core::{
    Changes, Pass, Producer, Records, Registrar, Renderer, Reported, Role, ViewMath,
};
use std::{
    cell::Cell,
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
};

#[derive(Clone, Copy, PartialEq, Data)]
struct Targets([u32; 2]);
components! { resources: [Targets], }
struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_mesh::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Targets([0, 1]));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            out.instance("mesh").look(Mesh {
                model: ModelId(0),
                tint: [255; 4],
            });
            let targets = out.resource::<Targets>(w).0;
            for (key, part) in targets.into_iter().enumerate() {
                if part != u32::MAX {
                    out.instance(&(key as u32)).look(PartTint {
                        model: ModelId(u32::from(part == 7)),
                        part: if part == 7 { 0 } else { part },
                        tint: if key == 0 {
                            [255, 0, 0, 255]
                        } else {
                            [0, 255, 0, 255]
                        },
                    });
                }
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(4.0)));
    }
}
fn model(parts: u32) -> Model {
    Model {
        vertices: [[-0.4, -0.4], [0.4, -0.4], [0.0, 0.4]]
            .map(|p| Vertex {
                position: Vec3::new(p[0], p[1], 0.0),
                colour: [255; 4],
            })
            .into(),
        indices: vec![0, 1, 2],
        parts: (0..parts)
            .map(|n| Part {
                indices: 0..3,
                pose: Pose {
                    translation: Vec3::new(n as f32 * 2.0 - 1.0, 0.0, 0.0),
                    ..Pose::IDENTITY
                },
                tint: [255; 4],
            })
            .collect(),
    }
}
#[test]
fn swapping_and_transferring_tint_targets_uses_the_complete_present() {
    for removal in [false, true] {
        transfer_check(false, removal);
    }
}
fn transfer_check(_seed: bool, removal: bool) {
    let mut sim = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
    let mut meshes = Meshes::new();
    meshes.model(model(2));
    #[cfg(debug_assertions)]
    if _seed {
        meshes.inject(MeshFault::TintBeforeRelease);
    }
    let mut r = Renderer::new(Default::default(), 1, 1);
    r.add(meshes);
    let mut v = view(32, 32);
    let mut gpu = open("part tint transfers").expect("a device for the pixel check");
    attach(&mut gpu, 0, [32, 32]).unwrap();
    let sequence: &[[u32; 2]] = if removal {
        &[[0, 1], [1, u32::MAX], [0, 1], [u32::MAX, 0]]
    } else {
        &[[0, 1], [1, 0], [u32::MAX, 1], [0, u32::MAX], [1, 0]]
    };
    for &targets in sequence {
        sim.edit(|w| w.insert_resource(Targets(targets)));
        advance(&mut r, &mut sim, &mut [&mut v], 0);
        let pixels = draw(&mut gpu, r.frame(&sim, &v, 1.0, target(0, 1)), 0).unwrap();
        for part in 0..2 {
            let colour = match targets.iter().position(|p| *p == part) {
                Some(0) => [255, 0, 0, 255],
                Some(_) => [0, 255, 0, 255],
                None => [255; 4],
            };
            assert_eq!(pixels[16 * 32 + 8 + part as usize * 16], colour);
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_tint_claim_before_release_is_refused() {
    for removal in [false, true] {
        assert!(std::panic::catch_unwind(|| transfer_check(true, removal)).is_err());
    }
}

// Catch at the producer boundary so the next submitted frame exposes any
// payload writes made before the refusal, without a resync repairing them.
struct CatchTint {
    meshes: Meshes,
    refused: Rc<Cell<bool>>,
}
impl Producer for CatchTint {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.meshes.register(r);
    }
    fn sync(&mut self, c: &Changes<'_>, r: &mut Records<'_>) {
        self.refused
            .set(catch_unwind(AssertUnwindSafe(|| self.meshes.sync(c, r))).is_err());
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.meshes.draw(role, pass);
    }
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        self.meshes.report(view, out);
    }
}
fn refusal_check(_seed: bool, bad: [u32; 2]) {
    let mut sim = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
    let mut meshes = Meshes::new();
    meshes.model(model(2));
    #[cfg(debug_assertions)]
    if _seed {
        meshes.inject(MeshFault::TintWithoutPreflight);
    }
    let refused = Rc::new(Cell::new(false));
    let mut r = Renderer::new(Default::default(), 1, 1);
    r.add(CatchTint {
        meshes,
        refused: refused.clone(),
    });
    let mut v = view(32, 32);
    let mut gpu = open("refused tint preserves pixels").expect("a device for the pixel check");
    attach(&mut gpu, 0, [32, 32]).unwrap();
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    assert!(!refused.get());
    let before = draw(&mut gpu, r.frame(&sim, &v, 1.0, target(0, 1)), 0).unwrap();
    sim.edit(|w| w.insert_resource(Targets(bad)));
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    assert!(refused.get(), "the invalid target must refuse");
    let after = draw(&mut gpu, r.frame(&sim, &v, 1.0, target(0, 1)), 0).unwrap();
    assert!(after == before, "refused tint changes no pixel");
    sim.edit(|w| w.insert_resource(Targets([0, 1])));
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    assert!(!refused.get());
    sim.edit(|w| w.insert_resource(Targets([1, 0])));
    advance(&mut r, &mut sim, &mut [&mut v], 0);
    assert!(!refused.get(), "the prior owners still permit a swap");
}
#[test]
fn refused_tint_targets_keep_the_previous_frame() {
    for bad in [[1, 8], [1, 1], [1, 7]] {
        refusal_check(false, bad);
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_tint_release_before_refusal_is_refused() {
    for bad in [[1, 8], [1, 1], [1, 7]] {
        assert!(catch_unwind(|| refusal_check(true, bad)).is_err());
    }
}
