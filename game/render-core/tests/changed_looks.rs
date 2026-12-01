//! A changed look whose record keeps its place is one record write: its value is
//! read where the look store holds it, its record is found from its entity index,
//! and nothing is removed, re-sorted or counted again (LLP 1183 §8).
#![cfg(debug_assertions)]
use crate::common;
use common::*;
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_mesh::{Mesh, Meshes, Model, ModelId, Part, Vertex};
use exact_game_render_core::*;

/// Still actors whose mesh's tint changes every tick.
struct Blink;
impl Game for Blink {
    type Args = u32;
    fn registration() -> Registration {
        Stage::registration().list(exact_game_mesh::list())
    }
    fn setup(w: &mut World, n: &u32) {
        Stage::setup(w, n);
    }
    fn tick(w: &mut World, _: &Input, _: &u32) {
        w.query::<&mut Actor>().for_each(|mut a| a.layer ^= 1);
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Actor>(w, |_, actor, out| {
            let tint = [255, 255, 255 * actor.layer as u8, 255];
            out.look(Mesh {
                model: ModelId(0),
                tint,
            });
        });
    }
}

fn meshes() -> Meshes {
    let vertex = |x: f32, y: f32| Vertex {
        position: Vec3::new(x, y, 0.0),
        colour: [255; 4],
    };
    let mut meshes = Meshes::new();
    meshes.model(Model {
        vertices: vec![vertex(0.0, 0.0), vertex(1.0, 0.0), vertex(0.0, 1.0)],
        indices: vec![0, 1, 2],
        parts: vec![Part {
            indices: 0..3,
            pose: Pose::IDENTITY,
            tint: [255; 4],
        }],
    });
    meshes
}

/// Laws at 8,000 and 64,000 changed looks, stated before the run: each changed
/// record is one record write of its 20 bytes; no record is removed; at most two
/// steps a record find it; no use of its payload is counted again; and the look
/// store takes two steps a look, the judge's probe in `present` and the renderer's
/// at the slot its change names.
fn cost(fault: Option<RenderFault>) -> Check {
    for n in [8_000u32, 64_000] {
        let mut sim = Sim::new::<Blink>(n, 1, Identity::default()).unwrap();
        let mut renderer = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
        renderer.add(meshes());
        inject(&mut renderer, fault);
        renderer.advance(&mut sim, &mut [], 3, &Settings::default());
        let before = (renderer.counters(), sim.looks().searches());
        renderer.advance(&mut sim, &mut [], 1, &Settings::default());
        let (after, searched) = (renderer.counters(), sim.looks().searches());
        let n = u64::from(n);
        let written = after.records_written - before.0.records_written;
        let removed = after.records_removed - before.0.records_removed;
        let bytes = after.bytes_uploaded - before.0.bytes_uploaded;
        let steps = after.record_key_comparisons - before.0.record_key_comparisons;
        let uses = after.record_uses_counted - before.0.record_uses_counted;
        let searches = searched - before.1;
        let changed = sim.looks().changes(sim.looks().serial() - 1).count() as u64;
        eprintln!(
            "N={n}: changed={changed} written={written} removed={removed} bytes={bytes} \
             key steps={steps} uses={uses} look searches={searches}"
        );
        ensure!(changed == n, "N={n}: {changed} looks changed, not {n}");
        ensure!(
            written == n && removed == 0 && bytes == 20 * n,
            "N={n}: {written} records written, {removed} removed, {bytes} bytes for {n} \
             changed looks"
        );
        ensure!(
            steps <= 2 * n,
            "N={n}: {steps} record key steps for {n} records"
        );
        ensure!(uses == 0, "N={n}: {uses} uses recounted");
        ensure!(
            searches <= 2 * n,
            "N={n}: {searches} look store steps searching changed rows"
        );
    }
    Ok(())
}

#[test]
fn a_changed_look_in_its_place_is_one_record_write() {
    cost(None).unwrap();
}

#[test]
fn seeded_a_changed_look_searched_by_key_is_refused() {
    refused(
        cost(Some(RenderFault::SearchChangedLook)),
        "look store steps searching changed rows",
    );
}

#[test]
fn seeded_an_entity_record_searched_by_key_is_refused() {
    refused(cost(Some(RenderFault::RecordKeySearch)), "record key steps");
}

#[test]
fn seeded_an_unchanged_payload_counted_again_is_refused() {
    refused(cost(Some(RenderFault::RenameUnchanged)), "uses recounted");
}
