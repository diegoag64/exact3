//! What meshes claim of themselves, with no GPU: a part's material is shared by
//! every owner of its model, a part lands where its owner's pose and its own put
//! it, a model is drawn from its own place in the geometry, and what a model and
//! a look are refused for. Each `seeded_` test is a failure a check must refuse.

use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_mesh::{Mesh, MeshFault, Meshes, Model, ModelId, Part, PartTint, Vertex};
use exact_game_render_core::{LookReport, Place, Renderer, Seen, TARGET_FORMAT};
use exact_gpu_device::{
    Capabilities, Command, Device, Frame, Handle, PresentTarget, Recorder, ReplyBody, SampleCount,
    Size as Extent, SubmissionId, SurfaceId, TextureDesc, TextureUsage,
};

type Check = Result<(), String>;

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        let holds: bool = $cond;
        if !holds {
            return Err(format!($($why)+));
        }
    };
}

/// One thing on the shelf: the model it shows and its own tint.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Item {
    model: u32,
    tint: u32,
}

/// A tint for one part of the first model, while `tint` is not zero.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Wash {
    part: u32,
    tint: u32,
}

components! {
    saved: [Item],
    resources: [Wash],
}

struct Shelf;

impl Game for Shelf {
    type Args = u32;

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_mesh::list())
            .list(exact_game_render_core::list())
    }

    /// Items four units apart on a grid 32 wide, from the origin, showing the
    /// first model.
    fn setup(w: &mut World, items: &u32) {
        w.insert_resource(Wash { part: 0, tint: 0 });
        for i in 0..*items {
            let item = Item {
                model: 0,
                tint: u32::MAX,
            };
            w.spawn((
                item,
                Transform(at((i % 32 * 4) as f32, (i / 32 * 4) as f32)),
            ));
        }
    }

    fn tick(_: &mut World, _: &Input, _: &u32) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Item>(w, |_, item, out| {
            out.look(Mesh {
                model: ModelId(item.model),
                tint: item.tint.to_le_bytes(),
            });
        });
        p.global(|out| {
            let wash = *out.resource::<Wash>(w);
            if wash.tint != 0 {
                out.instance("wash").look(PartTint {
                    model: ModelId(0),
                    part: wash.part,
                    tint: wash.tint.to_le_bytes(),
                });
            }
            // A mesh on a look instance, drawn at the instance's place.
            if wash.part == 9 {
                let mesh = Mesh {
                    model: ModelId(1),
                    tint: [255; 4],
                };
                out.instance("sign").look(mesh).look(Place(at(-8.0, 8.0)));
            }
        });
    }

    /// Four pixels a unit on a view 256 pixels high, the origin at its centre.
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(64.0)));
    }
}

fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    }
}

const ORANGE: [u8; 4] = [240, 130, 30, 255];
const PURPLE: [u8; 4] = [150, 60, 200, 255];
const TEAL: [u8; 4] = [30, 160, 150, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// A white rectangle about the origin, as four vertices and two triangles from
/// vertex `first`.
fn rectangle(width: f32, height: f32, first: u32) -> (Vec<Vertex>, Vec<u32>) {
    let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
    let vertex = |(x, y): (f32, f32)| Vertex {
        position: Vec3::new(x * width, y * height, 0.0),
        colour: [255; 4],
    };
    let indices = [0, 1, 2, 0, 2, 3].map(|index| first + index);
    (corners.map(vertex).to_vec(), indices.to_vec())
}

/// A model of three rectangles, each a part with its own place and tint, a model
/// of one square, and a model of one square whose vertices have a colour.
fn models() -> [Model; 3] {
    let (mut vertices, mut indices, mut parts) = (Vec::new(), Vec::new(), Vec::new());
    let shapes = [
        (1.0, 1.0, at(1.0, 0.0), ORANGE),
        (2.0, 1.0, at(-1.0, 2.0), PURPLE),
        (1.0, 3.0, at(0.0, -2.0), TEAL),
    ];
    for (width, height, pose, tint) in shapes {
        let (corners, drawn) = rectangle(width, height, vertices.len() as u32);
        let first = indices.len() as u32;
        vertices.extend(corners);
        indices.extend(drawn);
        parts.push(Part {
            indices: first..first + 6,
            pose,
            tint,
        });
    }
    let (corners, drawn) = rectangle(2.0, 2.0, 0);
    let square = |tint| Part {
        indices: 0..6,
        pose: Pose::IDENTITY,
        tint,
    };
    let coloured = corners.iter().map(|vertex| Vertex {
        colour: [255, 128, 255, 255],
        ..*vertex
    });
    [
        Model {
            vertices,
            indices,
            parts,
        },
        Model {
            vertices: corners.clone(),
            indices: drawn.clone(),
            parts: vec![square(RED)],
        },
        Model {
            vertices: coloured.collect(),
            indices: drawn,
            parts: vec![square([200, 100, 50, 255])],
        },
    ]
}

fn meshes(fault: Option<MeshFault>) -> Meshes {
    let mut meshes = Meshes::new();
    for model in models() {
        meshes.model(model);
    }
    #[cfg(debug_assertions)]
    if let Some(fault) = fault {
        meshes.inject(fault);
    }
    let _ = fault;
    meshes
}

/// A shelf of items, a view of it, and a renderer of meshes that has read both
/// after one tick.
fn shelf(items: u32, fault: Option<MeshFault>) -> (Sim, View, Renderer) {
    let mut sim = Sim::new::<Shelf>(items, 1, Identity::default()).unwrap();
    let size = Size {
        width: 256.0,
        height: 256.0,
    };
    let mut view = View::new(ViewId(0), size, 1.0);
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(meshes(fault));
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    (sim, view, renderer)
}

/// The item at an index.
fn item(sim: &Sim, index: u32) -> Entity {
    let mut found = None;
    sim.world().query::<&Item>().for_each_entity(|entity, _| {
        if entity.index == index {
            found = Some(entity);
        }
    });
    found.expect("an item at the index")
}

/// The records of one part of the first model.
fn part(report: &LookReport, part: u32) -> Vec<&Seen> {
    let of = |seen: &&Seen| seen.record.words[1] == part;
    report.seen.iter().filter(of).collect()
}

// Materials are shared.

fn materials_are_shared(fault: Option<MeshFault>) -> Check {
    for n in [1_000u32, 8_000] {
        let (mut sim, mut view, mut renderer) = shelf(n, fault);
        let first = renderer.counters();
        // The bound, stated before the run: a material is written once for each
        // part of the model, whatever the number of its owners.
        ensure!(
            first.payloads_written == 3 && first.records_written == 3 * n as u64,
            "N = {n}: {n} meshes of one model wrote {} payloads and {} records",
            first.payloads_written,
            first.records_written
        );
        let report = renderer.report(&sim, &view, 1.0);
        let named = |index: u32| part(&report, index)[0].record.payload;
        ensure!(
            (0..3).all(|index| part(&report, index)
                .iter()
                .all(|seen| seen.record.payload == named(index))),
            "N = {n}: two owners of one part name two payloads"
        );
        // One part's tint changes: one payload of 48 bytes is written, no record
        // is, and every owner's part has the tint.
        for (tint, shown) in [(RED, RED), ([0; 4], PURPLE)] {
            sim.edit(|w| {
                *w.resource_mut::<Wash>() = Wash {
                    part: 1,
                    tint: u32::from_le_bytes(tint),
                }
            });
            let before = renderer.counters();
            renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
            let now = renderer.counters();
            let (payloads, records, bytes) = (
                now.payloads_written - before.payloads_written,
                now.records_written - before.records_written,
                now.bytes_uploaded - before.bytes_uploaded,
            );
            ensure!(
                (payloads, records) == (1, 0) && bytes <= 48,
                "N = {n}: a part's tint changed wrote {payloads} payloads, {records} records \
                 and marked {bytes} bytes"
            );
            let report = renderer.report(&sim, &view, 1.0);
            let tinted = part(&report, 1);
            ensure!(
                tinted.len() == n as usize && tinted.iter().all(|seen| seen.placed.tint == shown),
                "N = {n}: after a part's tint changed to {tint:?}, an owner's part is not \
                 {shown:?}"
            );
            let others = part(&report, 0).into_iter().chain(part(&report, 2));
            ensure!(
                others.clone().count() == 2 * n as usize
                    && others
                        .clone()
                        .all(|seen| [ORANGE, TEAL].contains(&seen.placed.tint)),
                "N = {n}: a tint for one part changed another"
            );
        }
    }
    Ok(())
}

#[test]
fn a_models_materials_are_written_once_whatever_its_owners_at_two_sizes() {
    materials_are_shared(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_material_for_each_record_is_refused() {
    let found = materials_are_shared(Some(MeshFault::MaterialEach)).unwrap_err();
    let why = "N = 1000: 1000 meshes of one model wrote 3000 payloads";
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

// A part lands where its owner's pose and its own put it.

#[test]
fn a_part_is_reported_at_its_owners_pose_composed_with_its_own() {
    let (mut sim, mut view, mut renderer) = shelf(1, None);
    let owner = item(&sim, 0);
    // The owner stands at (2, 1), twice its size.
    sim.edit(|w| {
        w.require_mut::<Transform>(owner).0 = Pose {
            scale: Vec3::splat(2.0),
            ..at(2.0, 1.0)
        }
    });
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let report = renderer.report(&sim, &view, 1.0);
    assert_eq!(report.seen.len(), 3);
    // By hand, four pixels a unit from the centre. The first part is a unit
    // square at (1, 0) in the model: from (3, 0) to (5, 2) in the world. The
    // second is 2 by 1 at (-1, 2): from (-2, 4) to (2, 6). The third is 1 by 3
    // at (0, -2): from (1, -6) to (3, 0).
    let rects = [
        [140.0, 120.0, 148.0, 128.0],
        [120.0, 104.0, 136.0, 112.0],
        [132.0, 128.0, 140.0, 152.0],
    ];
    for (index, (rect, tint)) in rects.into_iter().zip([ORANGE, PURPLE, TEAL]).enumerate() {
        let seen = part(&report, index as u32)[0];
        assert_eq!(seen.owner, Owner::Entity(owner));
        assert_eq!(
            (seen.placed.rect, seen.placed.tint),
            (rect, tint),
            "part {index}"
        );
        assert_eq!(seen.placed.depth, 0.5);
    }
}

/// A part's colour is its vertex's, times its own tint, times its owner's look's,
/// channel by channel.
#[test]
fn a_parts_colour_is_its_vertexs_times_its_tint_times_its_owners() {
    let (mut sim, mut view, mut renderer) = shelf(1, None);
    let owner = item(&sim, 0);
    let tint = u32::from_le_bytes([128, 255, 255, 255]);
    sim.edit(|w| *w.require_mut::<Item>(owner) = Item { model: 2, tint });
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let report = renderer.report(&sim, &view, 1.0);
    assert_eq!(report.seen.len(), 1);
    // Red: 255 of 255, times 200, times 128 of 255. Green: 128 of 255, times 100.
    assert_eq!(report.seen[0].placed.tint, [100, 50, 50, 255]);
}

/// Every field of a mesh, a part tint and a model has a check in this file. A
/// field added to one fails to compile here until it is named beside the test
/// that changes it.
#[test]
fn every_field_of_a_mesh_and_of_a_model_is_checked() {
    let [model, _, _] = models();
    let Mesh {
        // `each_part_is_one_draw_of_its_own_indices_from_its_models_base_vertex`
        model: _,
        // `a_parts_colour_is_its_vertexs_times_its_tint_times_its_owners`
        tint: _,
    } = Mesh {
        model: ModelId(0),
        tint: [0; 4],
    };
    // `a_models_materials_are_written_once_whatever_its_owners_at_two_sizes`
    let PartTint {
        model: _,
        part: _,
        tint: _,
    } = PartTint {
        model: ModelId(0),
        part: 0,
        tint: [0; 4],
    };
    let Model {
        // `a_model_with_an_index_past_its_vertices_is_refused`
        vertices,
        indices: _,
        // `a_part_past_its_models_indices_is_refused`
        parts,
    } = model;
    let Part {
        // `each_part_is_one_draw_of_its_own_indices_from_its_models_base_vertex`
        indices: _,
        // `a_part_is_reported_at_its_owners_pose_composed_with_its_own`
        pose: _,
        tint: _,
    } = &parts[0];
    let Vertex {
        // `a_part_is_reported_at_its_owners_pose_composed_with_its_own`
        position: _,
        // `a_parts_colour_is_its_vertexs_times_its_tint_times_its_owners`
        colour: _,
    } = vertices[0];
}

// A model is drawn from its own place in the geometry.

fn submit(frame: &Frame) -> Check {
    let mut recorder = Recorder::new(1, Capabilities::default());
    recorder.attach(SurfaceId(0));
    let desc = TextureDesc {
        size: Extent {
            width: 256,
            height: 256,
        },
        format: TARGET_FORMAT,
        usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
        samples: SampleCount::One,
        layers: 0,
    };
    let mut whole = frame.clone();
    whole
        .commands
        .insert(0, Command::CreateTexture(Handle::new(0, 1), desc));
    recorder.submit(SubmissionId(1), &whole);
    for reply in recorder.poll() {
        if let ReplyBody::Refused(refusal) = reply.body {
            return Err(format!(
                "the device refuses command {}: {}",
                refusal.command_index, refusal.reason
            ));
        }
    }
    Ok(())
}

fn target() -> PresentTarget {
    PresentTarget::Surface {
        surface: SurfaceId(0),
        texture: Handle::new(0, 1),
    }
}

/// Each indexed draw of a frame: its indices, its base vertex and its instances.
fn draws(frame: &Frame) -> Vec<(u32, u32, i32, u32)> {
    let draw = |command: &Command| match command {
        Command::DrawIndexed(indices, base, instances) => Some((
            indices.start,
            indices.end,
            *base,
            instances.end - instances.start,
        )),
        _ => None,
    };
    frame.commands.iter().filter_map(draw).collect()
}

fn parts_are_drawn_as_parts(fault: Option<MeshFault>) -> Check {
    let (mut sim, mut view, mut renderer) = shelf(3, fault);
    // The third item shows the second model, and a look instance shows it too.
    let last = item(&sim, 2);
    sim.edit(|w| {
        w.require_mut::<Item>(last).model = 1;
        w.resource_mut::<Wash>().part = 9;
    });
    let before = renderer.counters().records_removed;
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    ensure!(
        renderer.counters().records_removed == before + 3,
        "an item that changed its model kept a part of the one it showed"
    );
    let frame = renderer.frame(&sim, &view, 1.0, target());
    submit(&frame)?;
    // Two items draw each of the first model's three parts, from its indices
    // and vertex zero; an item and an instance draw the second model's one part,
    // from where its indices and its vertices start among every model's.
    let want = vec![(0, 6, 0, 2), (6, 12, 0, 2), (12, 18, 0, 2), (18, 24, 12, 2)];
    ensure!(
        draws(&frame) == want,
        "a frame of two models draws {:?}, not {want:?}",
        draws(&frame)
    );
    let report = renderer.report(&sim, &view, 1.0);
    let squares: Vec<&Seen> = report
        .seen
        .iter()
        .filter(|seen| seen.placed.tint == RED)
        .collect();
    // The square is 2 by 2: at the item's place, (8, 0), and at the sign's.
    let rects: Vec<[f32; 4]> = squares.iter().map(|seen| seen.placed.rect).collect();
    ensure!(
        rects == [[156.0, 124.0, 164.0, 132.0], [92.0, 92.0, 100.0, 100.0]],
        "the second model is reported at {rects:?}"
    );
    ensure!(
        report.totals.records == 8 && report.totals.draws == 4,
        "the report counts {} records in {} draws",
        report.totals.records,
        report.totals.draws
    );
    Ok(())
}

#[test]
fn each_part_is_one_draw_of_its_own_indices_from_its_models_base_vertex() {
    parts_are_drawn_as_parts(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_every_record_drawn_with_every_parts_range_is_refused() {
    let found = parts_are_drawn_as_parts(Some(MeshFault::EveryPart)).unwrap_err();
    let why = "a frame of two models draws [(0, 6, 0, 6), (6, 12, 0, 6), (12, 18, 0, 6)";
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

// What a model and a look are refused for.

#[test]
#[should_panic(expected = "a part is whole triangles of the model's indices")]
fn a_part_past_its_models_indices_is_refused() {
    let [mut model, _, _] = models();
    model.parts[2].indices = 12..24;
    Meshes::new().model(model);
}

#[test]
#[should_panic(expected = "index the vertices given")]
fn a_model_with_an_index_past_its_vertices_is_refused() {
    let [mut model, _, _] = models();
    model.indices[4] = 12;
    Meshes::new().model(model);
}

#[test]
#[should_panic(expected = "name a part of a model given to `Meshes::model`")]
fn a_look_that_names_a_model_the_producer_was_not_given_is_refused() {
    let (mut sim, mut view, mut renderer) = shelf(1, None);
    let owner = item(&sim, 0);
    sim.edit(|w| w.require_mut::<Item>(owner).model = 7);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
}

#[test]
#[should_panic(expected = "give it one (`Meshes::model`) before it is added")]
fn a_producer_with_no_model_is_refused() {
    Renderer::new(Capabilities::default(), 1, 1).add(Meshes::new());
}

const BLUE: [u8; 4] = [0, 0, 255, 255];

struct ScopedTint;
impl Game for ScopedTint {
    type Args = bool;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_mesh::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &bool) {
        w.spawn((
            Item {
                model: 0,
                tint: u32::MAX,
            },
            Transform(Pose::IDENTITY),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &bool) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Item>(w, |_, item, out| {
            out.look(Mesh {
                model: ModelId(item.model),
                tint: item.tint.to_le_bytes(),
            });
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(64.0)));
        if v.anchor("part0").is_some() {
            v.instance("wash").look(PartTint {
                model: ModelId(0),
                part: 0,
                tint: RED,
            });
        } else if v.anchor("part1").is_some() {
            v.instance("wash").look(PartTint {
                model: ModelId(0),
                part: 1,
                tint: BLUE,
            });
        }
    }
}

#[test]
fn two_views_tinting_different_parts_under_the_same_owner_stay_independent() {
    let mut sim = Sim::new::<ScopedTint>(false, 1, Identity::default()).unwrap();
    let size = Size {
        width: 256.0,
        height: 256.0,
    };
    let mut v0 = View::new(ViewId(0), size, 1.0).with_anchor("part0", Rect::default());
    let mut v1 = View::new(ViewId(1), size, 1.0).with_anchor("part1", Rect::default());
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(meshes(None));
    renderer.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default());
    let report = renderer.report(&sim, &v0, 1.0);
    assert_eq!(part(&report, 0)[0].placed.tint, RED);
    assert_eq!(part(&report, 1)[0].placed.tint, BLUE);

    renderer.forget(ViewId(1));
    let report = renderer.report(&sim, &v0, 1.0);
    assert_eq!(part(&report, 0)[0].placed.tint, RED);
    assert_eq!(part(&report, 1)[0].placed.tint, PURPLE);
}

#[test]
#[should_panic(expected = "two `PartTint` looks tint part 0 of model 0")]
fn two_views_tinting_the_same_part_under_the_same_owner_are_refused() {
    let mut sim = Sim::new::<ScopedTint>(true, 1, Identity::default()).unwrap();
    let size = Size {
        width: 256.0,
        height: 256.0,
    };
    let mut v0 = View::new(ViewId(0), size, 1.0).with_anchor("part0", Rect::default());
    let mut v1 = View::new(ViewId(1), size, 1.0).with_anchor("part0", Rect::default());
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(meshes(None));
    renderer.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default());
}
