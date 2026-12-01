//! Boundary parts and shared materials, checked in both views' framebuffers.
#![cfg(not(target_arch = "wasm32"))]
use crate::common;
use common::device::*;
use common::*;
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_mesh::{Mesh, Meshes, Model, ModelId, Part, PartTint, Vertex};
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;

#[derive(Clone, Copy, PartialEq, Data)]
struct Item;
components! { saved: [Item], }
struct Gallery;
impl Game for Gallery {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_mesh::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Item, Transform(Pose::IDENTITY)));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Item>(w, |_, _, out| {
            out.look(Mesh {
                model: ModelId(1),
                tint: [255; 4],
            });
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
        if v.anchor("wash").is_some() {
            v.instance("wash").look(PartTint {
                model: ModelId(1),
                part: 255,
                tint: [0, 0, 255, 255],
            });
        }
    }
}
fn models() -> Meshes {
    let vertices = [(-0.4, -0.4), (0.4, -0.4), (0.4, 0.4), (-0.4, 0.4)]
        .map(|(x, y)| Vertex {
            position: Vec3::new(x, y, 0.0),
            colour: [255; 4],
        })
        .to_vec();
    let mut model = Model {
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
        parts: vec![Part {
            indices: 0..6,
            pose: Pose::IDENTITY,
            tint: [255; 4],
        }],
    };
    let mut meshes = Meshes::new();
    meshes.model(model.clone());
    model.parts = (0..256)
        .map(|i| Part {
            indices: 0..6,
            pose: Pose {
                translation: Vec3::new((i % 16) as f32 - 7.5, (i / 16) as f32 - 7.5, 0.0),
                ..Pose::IDENTITY
            },
            tint: [255; 4],
        })
        .collect();
    meshes.model(model);
    meshes
}
fn gallery(
    fault: Option<RenderFault>,
    mesh: Option<exact_game_mesh::MeshFault>,
) -> (Sim, View, View, Renderer) {
    let mut sim = Sim::new::<Gallery>((), 1, Identity::default()).unwrap();
    let (mut a, mut b) = (view_of(0, 256, 256), view_of(1, 256, 256));
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    // Mesh fault injection needs mutable models only in development builds.
    #[cfg(debug_assertions)]
    let mut models = models();
    #[cfg(not(debug_assertions))]
    let models = models();
    #[cfg(debug_assertions)]
    if let Some(fault) = mesh {
        models.inject(fault);
    }
    let _ = mesh;
    renderer.add(models);
    inject(&mut renderer, fault);
    advance(&mut renderer, &mut sim, &mut [&mut a, &mut b], 2);
    (sim, a, b, renderer)
}
fn last_part(test: &str, fault: Option<exact_game_mesh::MeshFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    attach(&mut device, 0, [256, 256])?;
    let (sim, a, _, mut renderer) = gallery(None, fault);
    let report = renderer.report(&sim, &a, 1.0);
    let pixels = draw(&mut device, renderer.frame(&sim, &a, 1.0, target(0, 1)), 0)?;
    ensure!(
        pixels[8 * 256 + 248] == [255; 4],
        "last part pixel is {:?}",
        pixels[8 * 256 + 248]
    );
    ensure!(
        report.totals.records == 256 && report.totals.draws == 256,
        "256 parts reported {} draws",
        report.totals.draws
    );
    ensure!(
        pixels == paint(&report),
        "pixels differ from the part report"
    );
    Ok(())
}
#[test]
fn model_one_draws_all_256_parts() {
    last_part("model_one_draws_all_256_parts", None).unwrap();
}

fn shared_tint(test: &str, fault: Option<RenderFault>) -> Check {
    let Some(mut device) = open(test) else {
        return Ok(());
    };
    for i in 0..2 {
        attach(&mut device, i, [256, 256])?;
    }
    let (sim, mut a, b, mut renderer) = gallery(fault, None);
    for v in [&a, &b] {
        draw(
            &mut device,
            renderer.frame(&sim, v, 1.0, target(v.id().0, 1)),
            v.id().0,
        )?;
    }
    ensure!(
        !renderer.wants_frame(&sim, &a) && !renderer.wants_frame(&sim, &b),
        "views did not settle"
    );
    a = a.with_anchor(
        "wash",
        Rect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        },
    );
    sim.view(&mut a, &Settings::default());
    renderer.sync(&sim, &[&a]);
    ensure!(
        renderer.wants_frame(&sim, &a) && renderer.wants_frame(&sim, &b),
        "shared tint left a settled view asleep"
    );
    for v in [&a, &b] {
        let report = renderer.report(&sim, v, 1.0);
        let pixels = draw(
            &mut device,
            renderer.frame(&sim, v, 1.0, target(v.id().0, 1)),
            v.id().0,
        )?;
        ensure!(
            pixels[8 * 256 + 248] == [0, 0, 255, 255],
            "changed tint is absent from view {} framebuffer: {:?}",
            v.id().0,
            pixels[8 * 256 + 248]
        );
        ensure!(
            pixels == paint(&report),
            "pixels differ from the part report"
        );
    }
    Ok(())
}
#[test]
fn a_shared_tint_wakes_and_changes_both_views() {
    shared_tint("a_shared_tint_wakes_and_changes_both_views", None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_last_part_bound_is_refused() {
    refused(
        last_part(
            "seeded_last_part_bound",
            Some(exact_game_mesh::MeshFault::LastPartWrap),
        ),
        "last part pixel",
    );
}
#[cfg(debug_assertions)]
#[test]
fn seeded_shared_change_that_leaves_views_asleep_is_refused() {
    refused(
        shared_tint("seeded_shared_change", Some(RenderFault::SharedAsleep)),
        "shared tint left a settled view asleep",
    );
}
#[cfg(debug_assertions)]
#[test]
fn seeded_payload_upload_omission_is_refused_by_pixels() {
    refused(
        shared_tint(
            "seeded_payload_upload",
            Some(RenderFault::PayloadNotUploaded),
        ),
        "changed tint is absent",
    );
}
