#![allow(dead_code)]
use exact_game_2d::{Atlas, Sprite};
use exact_game_core::{
    math::{Pose, Vec2, Vec3},
    *,
};
use exact_game_physics_kinematic::{self as kinematic, Character};
use exact_game_scenario::{Expect, Pin, PlayerStart, Scenario, Start, Step};
use exact_game_spatial::Grid;
use exact_game_tiles::{Cell, Layer, Obstacles, Rect, TileLayer, Tiles, ONE_WAY, SOLID};
#[derive(Clone, Copy, Data)]
pub struct Actor {
    pub velocity: f32,
    pub grounded: bool,
}
#[derive(Clone, Copy, Data)]
pub struct Terrain;
components! { saved: [Actor, Terrain], }
struct Cells;
impl Grid for Cells {
    const CELL: f32 = 4.0;
    const COARSE: u32 = 32;
}
struct Limits;
impl kinematic::Limits for Limits {
    const PAIRS: usize = 32;
}
pub struct Level;
pub fn registration() -> Registration {
    kinematic::register::<Limits>(exact_game_collide::register::<Cells>(
        Registration::new()
            .list(list())
            .list(exact_game_tiles::list())
            .paged::<Layer>()
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list()),
    ))
}
impl Game for Level {
    type Args = ();
    fn registration() -> Registration {
        registration()
    }
    fn setup(w: &mut World, _: &()) {
        let legend = [
            ('.', Cell::EMPTY),
            (
                '#',
                Cell {
                    tile: 1,
                    flags: SOLID,
                },
            ),
            (
                '=',
                Cell {
                    tile: 2,
                    flags: ONE_WAY,
                },
            ),
        ];
        w.insert_resource(Layer::from_text([0, 0], include_str!("level.txt"), &legend).unwrap());
        w.spawn((Terrain, Transform(Pose::IDENTITY)));
        let mut character = Character::new(0.25, 1.5).in_plane(Vec3::Z);
        character.step = 1.1;
        w.spawn((
            Actor {
                velocity: 0.0,
                grounded: false,
            },
            character,
            Transform(Pose {
                translation: Vec3::new(2.0, 2.0, 0.0),
                ..Pose::IDENTITY
            }),
        ));
    }
    fn tick(w: &mut World, input: &Input, _: &()) {
        let entity = w.query::<&Actor>().iter().next().unwrap().0;
        let terrain = w.query::<&Terrain>().iter().next().unwrap().0;
        let state = *w.require::<Actor>(entity);
        let mut velocity = state.velocity - 0.015;
        if input.player(Player(0)).pressed("jump") && state.grounded {
            velocity = 0.35;
        }
        let dx = if input.player(Player(0)).held("right") {
            0.125
        } else {
            0.0
        };
        let layer = w.resource::<Layer>().clone();
        let walked = kinematic::walk_against(
            w,
            entity,
            Vec3::new(dx, velocity, 0.0),
            &Obstacles {
                layer: &layer,
                entity: terrain,
                on: 1,
            },
        );
        *w.require_mut::<Actor>(entity) = Actor {
            velocity: if walked.grounded { 0.0 } else { velocity },
            grounded: walked.grounded,
        };
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let layer = out.resource::<Layer>(w);
            out.instance("level").look(TileLayer::new(&layer));
        });
        p.each::<Actor>(w, |_, _, out| {
            out.look(Sprite::cell(0, Vec2::new(0.5, 1.5)));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(
            Pose {
                translation: Vec3::new(32.0, 12.0, 0.0),
                ..Pose::IDENTITY
            },
            Lens::orthographic(24.0),
        ));
    }
}
pub fn tiles() -> Tiles {
    Tiles::new(Atlas::flat(
        1,
        2,
        &[[50, 180, 70, 255], [240, 180, 40, 255]],
    ))
}
pub fn scenario(pin: Option<u64>) -> Scenario {
    Scenario::new(
        "tile level",
        Start::new(&(), 7, Identity::default())
            .player(PlayerStart::new(Player(0), &["right", "jump"])),
    )
    .step(Step::hold(Player(0), "right", 180))
    .step(Step::press(Player(0), "jump"))
    .step(Step::hold(Player(0), "right", 420))
    .expect(Expect::pin(Pin {
        world: pin,
        ..Pin::default()
    }))
}
pub const PIN: u64 = 0x6db0_ca66_2782_1aa9;
pub fn digest() -> u64 {
    contact_order();
    let report = scenario(Some(PIN)).run::<Level>();
    assert_eq!(report.summary.failed + report.summary.refused, 0);
    report.pins[0].world
}
pub fn actor_position(sim: &Sim) -> Vec3 {
    let w = sim.world();
    let e = w.query::<&Actor>().iter().next().unwrap().0;
    w.require::<Transform>(e).0.translation
}
pub fn fixture_layer() -> Layer {
    let mut layer = Layer::default();
    layer.fill(
        Rect {
            min: [0, 0],
            max: [16, 1],
        },
        Cell {
            tile: 1,
            flags: SOLID,
        },
    );
    layer
}

pub fn contact_order() {
    use exact_game_collide::{Cast, Filter, Hit, Placed, Shape, Source};
    let mut layer = Layer::default();
    for cell in [[0, 1], [1, 0]] {
        layer.set(
            cell,
            Cell {
                tile: 1,
                flags: SOLID,
            },
        );
    }
    let entity = Entity {
        index: 7,
        generation: 0,
    };
    let cast = Cast {
        shape: Shape::Box { half: Vec3::ZERO },
        pose: Pose {
            translation: Vec3::new(2.0, 2.0, 0.0),
            ..Pose::IDENTITY
        },
        motion: Vec3::new(-2.0, -2.0, 0.0),
        filter: Filter::ALL,
    };
    let mut hits = Vec::new();
    let shape = Placed::new(&cast.shape, Vec3::ZERO, &cast.pose).unwrap();
    let tiles = Obstacles {
        layer: &layer,
        entity,
        on: 1,
    };
    tiles.sweep(&shape, cast.motion, &mut |part, touch| {
        let mut hit = Hit::of(entity, &touch);
        hit.part = Some(part);
        hits.push(hit);
    });
    let box_shape = Placed::new(
        &Shape::Box {
            half: Vec3::new(0.5, 0.5, 1024.0),
        },
        Vec3::ZERO,
        &Pose {
            translation: Vec3::new(0.5, 1.5, 0.0),
            ..Pose::IDENTITY
        },
    )
    .unwrap();
    hits.push(Hit::of(
        entity,
        &exact_game_collide::sweep(&shape, cast.motion, &box_shape).unwrap(),
    ));
    hits.sort_by(Hit::order);
    assert_eq!(hits.len(), 3);
    assert_eq!(
        hits.iter()
            .map(|h| h.part.map(exact_game_collide::Part::as_cell))
            .collect::<Vec<_>>(),
        [None, Some([0, 1]), Some([1, 0])]
    );
    assert!(hits.iter().all(|h| h.distance == hits[0].distance));
}
