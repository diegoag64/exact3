//! A tile far from the origin, through the layer's real path as a collision
//! source: a ray and a sweep that meet a solid cell at `[32768, 0]`,
//! `[-32769, 5]` and `[4_000_000, -4_000_000]` name that cell, a changed chunk
//! there names its least cell, and a trigger update after the edit answers.
//! The seed is a source that names its cells as a part packed in 16 bits an
//! axis did, which refuses each of them.
#![forbid(unsafe_code)]
use exact_game_collide::{self as collide, Cast, Changes, Filter, Part, Placed, Ray, Shape};
use exact_game_collide::{Collider, Source, Touch};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, touching};
use exact_game_spatial::Grid;
use exact_game_tiles::{Cell, Layer, Obstacles, CHUNK, SOLID};
use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

const FAR: [[i32; 2]; 3] = [[32768, 0], [-32769, 5], [4_000_000, -4_000_000]];

struct Cells;
impl Grid for Cells {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 32;
}
struct Budget;
impl kinematic::Limits for Budget {
    const PAIRS: usize = 8;
}

/// An empty layer, its owner, and a small sensor at the origin that touches
/// the layer's layer.
struct Far;
impl Game for Far {
    type Args = ();
    fn registration() -> Registration {
        let r = Registration::new()
            .list(exact_game_tiles::list())
            .paged::<Layer>()
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list());
        kinematic::register::<Budget>(collide::register::<Cells>(r))
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Layer::default());
        touching::begin(w);
        w.spawn((Transform(Pose::IDENTITY),));
        let sensor = Collider::sensor(Shape::Sphere { radius: 0.3 })
            .on(2)
            .touches(1);
        w.spawn((Transform(Pose::IDENTITY), sensor));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

const OWNER: Entity = Entity {
    index: 0,
    generation: 0,
};

/// How the source under test names a cell's part.
type Naming = fn([i32; 2]) -> Part;

/// The layer as a source, each part it names made again by `name`.
struct Named<'a> {
    tiles: Obstacles<'a>,
    name: Naming,
}

impl Source for Named<'_> {
    fn owner(&self) -> Entity {
        self.tiles.owner()
    }
    fn on(&self) -> u32 {
        self.tiles.on()
    }
    fn sweep(&self, shape: &Placed, motion: Vec3, hit: &mut dyn FnMut(Part, Touch)) {
        let name = self.name;
        self.tiles
            .sweep(shape, motion, &mut |p, t| hit(name(p.as_cell()), t));
    }
    fn overlaps(&self, shape: &Placed) -> bool {
        self.tiles.overlaps(shape)
    }
}

impl Changes for Named<'_> {
    fn changes(
        &self,
        seen: &mut Option<Rc<dyn Any>>,
        changed: &mut dyn FnMut(Part, Vec3, Vec3),
    ) -> bool {
        let name = self.name;
        self.tiles
            .changes(seen, &mut |p, lo, hi| changed(name(p.as_cell()), lo, hi))
    }
}

/// The part as the source names it.
fn real(cell: [i32; 2]) -> Part {
    Part::cell(cell)
}

/// The seed: a part packed in 16 bits an axis, which has no part past 32,767
/// from the origin.
fn packed(cell: [i32; 2]) -> Part {
    let (Ok(_), Ok(_)) = (i16::try_from(cell[0]), i16::try_from(cell[1])) else {
        panic!("a part packed in 16 bits an axis has no cell {cell:?}")
    };
    Part::cell(cell)
}

/// What a panic said.
fn said(why: Box<dyn Any + Send>) -> String {
    why.downcast_ref::<String>()
        .cloned()
        .or_else(|| why.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// A ray and a sweep toward the cell from two and a half cells before it, the
/// chunk the edit changed, and a trigger update after the edit: what names
/// the cell names it, and the update answers.
fn far(cell: [i32; 2], name: Naming) -> Result<(), String> {
    let mut sim = Sim::new::<Far>((), 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    let done = catch_unwind(AssertUnwindSafe(|| {
        sim.edit(|w| {
            let source = |layer| Named {
                tiles: Obstacles {
                    layer,
                    entity: OWNER,
                    on: 1,
                },
                name,
            };
            let empty = w.resource::<Layer>().clone();
            let mut seen = None;
            let first = source(&empty).changes(&mut seen, &mut |_, _, _| {});
            touching::update_with(w, &[&source(&empty)]);
            let tile = Cell {
                tile: u16::from(SOLID),
                flags: SOLID,
            };
            w.resource_mut::<Layer>().set(cell, tile);
            let layer = w.resource::<Layer>().clone();
            let mut chunks = Vec::new();
            let held = source(&layer).changes(&mut seen, &mut |p, _, _| chunks.push(p));
            let least = cell.map(|v| v.div_euclid(CHUNK) * CHUNK);
            let chunks: Vec<[i32; 2]> = chunks.iter().map(|p| p.as_cell()).collect();
            if first || !held || chunks != [least] {
                return Err(format!(
                    "the cell {cell:?} set, the changed chunks named {chunks:?}, not {least:?}"
                ));
            }
            let heard = touching::update_with(w, &[&source(&layer)]).iter().count();
            if heard != 0 {
                return Err(format!("a far edit made {heard} contacts at the origin"));
            }
            let tiles = source(&layer);
            let sources: [&dyn Source; 1] = [&tiles];
            let view = collide::among(w, &sources);
            let from = Vec3::new(cell[0] as f32 - 2.5, cell[1] as f32 + 0.5, 0.0);
            let ray = Ray {
                origin: from,
                direction: Vec3::X,
                max: 10.0,
                filter: Filter::ALL,
            };
            let cast = Cast {
                shape: Shape::Sphere { radius: 0.25 },
                pose: Pose {
                    translation: from,
                    ..Pose::IDENTITY
                },
                motion: Vec3::new(10.0, 0.0, 0.0),
                filter: Filter::ALL,
            };
            let hits = [view.raycast(&ray), view.sweep(&cast)];
            let named = hits.map(|h| h.map(|h| (h.entity, h.part.map(Part::as_cell))));
            let want = Some((OWNER, Some(cell)));
            if named != [want, want] {
                return Err(format!(
                    "a ray and a sweep toward the cell {cell:?} named {named:?}"
                ));
            }
            Ok(())
        })
    }));
    done.unwrap_or_else(|why| Err(format!("the cell {cell:?} was refused: {}", said(why))))
}

#[test]
fn a_far_tile_is_named_by_its_cell_in_a_hit_and_a_changed_chunk() {
    for cell in FAR {
        far(cell, real).unwrap();
    }
}

#[test]
fn seeded_a_part_packed_in_16_bits_an_axis_is_refused() {
    for cell in FAR {
        let why = far(cell, packed).expect_err("a far cell was named in 16 bits");
        eprintln!("refused: {why}");
        assert!(why.contains("was refused"), "{why}");
    }
}
