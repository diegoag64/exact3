//! Tiles as a collision source (LLP 1183.008.010 H2, H3): a tile set solid
//! beneath a resting sensor makes a pair in that update, and cleared ends it,
//! visiting only the sensors over the changed chunk, at 64 and at 4,096
//! sensors; and a ray and a sweep through the colliders see a tile, under the
//! layer's owner, with its cell.
#![forbid(unsafe_code)]
use exact_game_collide::{self as collide, Cast, Collider, Contact, Filter, Phase, Ray, Shape};
use exact_game_core::engine::EngineKey;
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, touching, Seed};
use exact_game_spatial::Grid;
use exact_game_tiles::{Cell, Layer, Obstacles, SOLID};
use std::any::Any;

struct Cells;
impl Grid for Cells {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 32;
}
struct Budget;
impl kinematic::Limits for Budget {
    const PAIRS: usize = 64;
}

struct Meter(EngineKey);
impl Capability for Meter {
    fn name(&self) -> &'static str {
        "tile-source-meter"
    }
    fn checkpoint(&self) -> Box<dyn Any> {
        Box::new(())
    }
    fn restore(&mut self, _: &dyn Any) {}
    fn save(&self, _: &mut data::Writer) {}
    fn load(&mut self, _: &mut data::Reader) -> Result<(), data::DecodeError> {
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Bytes(0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// An empty layer, its owner, and `n` small sensors, one over every other
/// cell of a square, touching the layer's layer.
struct Ground;
impl Game for Ground {
    type Args = u32;
    fn registration() -> Registration {
        let r = Registration::new()
            .list(exact_game_tiles::list())
            .paged::<Layer>()
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list());
        kinematic::register::<Budget>(collide::register::<Cells>(r))
            .capability(None, |key| Box::new(Meter(key)))
    }
    fn setup(w: &mut World, n: &u32) {
        w.insert_resource(Layer::default());
        touching::begin(w);
        w.spawn((Transform(Pose::IDENTITY),));
        let side = (*n as f64).sqrt() as u32;
        for k in 0..*n {
            let cell = [2 * (k % side) as i32, 2 * (k / side) as i32];
            let at = Vec3::new(cell[0] as f32 + 0.5, cell[1] as f32 + 0.5, 0.0);
            let sensor = Collider::sensor(Shape::Sphere { radius: 0.3 })
                .on(2)
                .touches(1);
            w.spawn((
                Transform(Pose {
                    translation: at,
                    ..Pose::IDENTITY
                }),
                sensor,
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

const OWNER: Entity = Entity {
    index: 0,
    generation: 0,
};

/// An update against the layer as it is, and the sensors it visited.
fn update(w: &mut World) -> (Vec<Contact>, u64) {
    let key = w.capability::<Meter>().0;
    kinematic::reset_work(w, &key);
    let layer = w.resource::<Layer>().clone();
    let tiles = Obstacles {
        layer: &layer,
        entity: OWNER,
        on: 1,
    };
    let heard = touching::update_with(w, &[&tiles])
        .iter()
        .copied()
        .collect();
    (heard, kinematic::work(w, &key).looked)
}

fn set(w: &mut World, cell: [i32; 2], flags: u8) {
    let tile = Cell {
        tile: u16::from(flags),
        flags,
    };
    w.resource_mut::<Layer>().set(cell, tile);
}

/// The sensors over the chunk of the cell `[2, 2]`: one over every other cell
/// of an 8 by 8 chunk.
const OVER_A_CHUNK: u64 = 16;

fn beneath(n: u32, seeds: &[Seed]) -> Result<(), String> {
    let mut sim = Sim::new::<Ground>(n, 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    sim.edit(|w| {
        #[cfg(debug_assertions)]
        seeds.iter().for_each(|s| kinematic::inject(w, *s));
        let _ = seeds;
        let (first, _) = update(w);
        if !first.is_empty() {
            return Err(format!(
                "over an empty layer the first update heard {first:?}"
            ));
        }
        let (quiet, looked) = update(w);
        if !quiet.is_empty() || looked != 0 {
            return Err(format!(
                "nothing changed, and an update heard {quiet:?}, visiting {looked}"
            ));
        }
        let sensor = Entity {
            index: 1 + n.isqrt() + 1,
            generation: 0,
        };
        for (flags, phase) in [(SOLID, Phase::Began), (0, Phase::Ended)] {
            set(w, [2, 2], flags);
            let (heard, looked) = update(w);
            eprintln!("{n} sensors, the tile beneath one set to {flags}: {looked} visited");
            let want = [Contact::new(sensor, OWNER, phase)];
            if heard != want {
                return Err(format!(
                    "at {n} sensors, the tile beneath a resting sensor set to {flags}: the update \
                     heard {heard:?}, not {want:?}"
                ));
            }
            let bound = if cfg!(debug_assertions) {
                OVER_A_CHUNK
            } else {
                0
            };
            if looked > bound {
                return Err(format!(
                    "at {n} sensors, a tile changed beneath one; the update visited {looked}, \
                     past the {bound} over its chunk"
                ));
            }
        }
        Ok(())
    })
}

#[test]
fn a_tile_beneath_a_resting_sensor_makes_and_ends_a_pair_visiting_its_chunk_alone() {
    for n in [64, 4_096] {
        beneath(n, &[]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_triggers_that_revisit_only_moved_colliders_are_refused() {
    let why = beneath(64, &[Seed::SourceChangeUnseen]).unwrap_err();
    eprintln!("refused: {why}");
    assert!(why.contains("the tile beneath a resting sensor"), "{why}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_update_that_visits_every_sensor_is_refused() {
    let why = beneath(4_096, &[Seed::LooksAtAll]).unwrap_err();
    eprintln!("refused: {why}");
    assert!(why.contains("visiting 4096"), "{why}");
}

#[test]
fn a_ray_and_a_sweep_see_a_tile() {
    let mut sim = Sim::new::<Ground>(1, 1, Identity::default()).unwrap();
    sim.edit(|w| {
        set(w, [5, 0], SOLID);
        let layer = w.resource::<Layer>().clone();
        let tiles = Obstacles {
            layer: &layer,
            entity: OWNER,
            on: 1,
        };
        let sources: [&dyn collide::Source; 1] = [&tiles];
        let view = collide::among(w, &sources);
        let ray = Ray {
            origin: Vec3::new(1.0, 0.5, 0.0),
            direction: Vec3::X,
            max: 10.0,
            filter: Filter::ALL,
        };
        let hit = view.raycast(&ray).expect("the ray meets the tile");
        assert_eq!(
            (hit.entity, hit.part.map(exact_game_collide::Part::as_cell)),
            (OWNER, Some([5, 0]))
        );
        assert!((hit.distance - 4.0).abs() < 1e-5 && hit.normal == Vec3::new(-1.0, 0.0, 0.0));
        let cast = Cast {
            shape: Shape::Sphere { radius: 0.25 },
            pose: Pose {
                translation: Vec3::new(1.0, 0.5, 0.0),
                ..Pose::IDENTITY
            },
            motion: Vec3::new(10.0, 0.0, 0.0),
            filter: Filter::ALL,
        };
        let hit = view.sweep(&cast).expect("the sweep meets the tile");
        assert_eq!(
            (hit.entity, hit.part.map(exact_game_collide::Part::as_cell)),
            (OWNER, Some([5, 0]))
        );
        assert!((hit.distance - 3.75).abs() < 1e-5);
        let past = Ray {
            filter: Filter::layers(2),
            ..ray
        };
        assert_eq!(
            view.raycast(&past),
            None,
            "a ray on other layers passes the tile"
        );
    });
}
