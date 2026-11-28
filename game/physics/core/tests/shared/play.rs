use super::{physics, surface};
use exact_game_core::{
    components, Data, Entity, ForkBudget, Game, Identity, Input, InputEvent, InputKind, Player,
    Pointer, PointerPhase, Ray, Registration, Sim, Tick, Transform, World,
};
use exact_game_math::{Pose, Vec3};
use physics::{EntityKey, Motion, Shape};

const FIRST: u64 = 48;
const END: u64 = 90;
const PUSH: u64 = 54;
const PICK: u64 = 60;
const PLATFORM_START: f32 = -2.;

#[derive(Clone, Copy, Debug, Data)]
struct PlayState {
    platform: Entity,
    rider: Entity,
    falling: Entity,
    character: Entity,
    picked: Option<EntityKey>,
    occupants: [Option<EntityKey>; 8],
    carried: bool,
}

#[derive(Clone, Copy, Debug, Default, Data)]
pub struct Args {
    drop_push: bool,
}

components! { resources: [PlayState], }

struct Play;

fn pose(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.),
        ..Pose::IDENTITY
    }
}

fn add(w: &mut World, motion: Motion, at: Pose, shape: Shape) -> Entity {
    surface::spawn(w, motion, at, shape)
}

fn block(x: f32, y: f32) -> Shape {
    Shape::Box {
        half: Vec3::new(x, y, 0.5),
    }
}

impl Game for Play {
    type Args = Args;

    fn registration() -> Registration {
        physics::register(Registration::new().list(list()))
    }

    fn setup(w: &mut World, _: &Args) {
        physics::initialize(
            w,
            Some(physics::Limits {
                max_entity_slots: 64,
                max_bodies: 32,
                max_colliders: 32,
                max_active_pairs: 128,
                max_manifolds: 128,
                max_touching_pairs: 128,
                max_constraint_rows: 512,
                max_scratch_bytes: 1 << 20,
                max_map_row_slots: 128,
                ..Default::default()
            }),
        );
        for (x, y, shape) in [
            (0., -0.25, block(6., 0.25)),
            (-6., 2., block(0.25, 2.)),
            (6., 2., block(0.25, 2.)),
            (
                0.,
                2.,
                Shape::Box {
                    half: Vec3::new(6., 2., 0.25),
                },
            ),
        ]
        .into_iter()
        .take(if surface::SPATIAL { 4 } else { 3 })
        {
            // The spatial container has a back wall.
            let mut at = pose(x, y);
            if x == 0. && y == 2. {
                at.translation.z = -0.75;
            }
            add(w, Motion::Static, at, shape);
        }
        let platform = add(
            w,
            Motion::Kinematic,
            pose(PLATFORM_START, 0.75),
            block(1.2, 0.25),
        );
        let rider = add(
            w,
            Motion::Dynamic,
            pose(PLATFORM_START, 2.),
            block(0.25, 0.25),
        );
        let falling = add(
            w,
            Motion::Dynamic,
            pose(0.5, 3.),
            Shape::Sphere { radius: 0.25 },
        );
        let character = add(
            w,
            Motion::Dynamic,
            pose(3., 0.55),
            Shape::Capsule {
                half_height: 0.30,
                radius: 0.25,
            },
        );
        w.insert_resource(PlayState {
            platform,
            rider,
            falling,
            character,
            picked: None,
            occupants: [None; 8],
            carried: false,
        });
    }

    fn tick(w: &mut World, input: &Input, args: &Args) {
        let state = *w.resource::<PlayState>();
        let tick = w.tick().0;
        if tick >= FIRST {
            let x = PLATFORM_START + (tick - FIRST + 1) as f32 * 0.0125;
            physics::move_kinematic(
                w,
                state.platform,
                physics::KinematicMotion::Pose(pose(x, 0.75)),
            )
            .unwrap();
        }
        let input = input.player(Player(0));
        if input.pressed("push") && !args.drop_push {
            surface::push(w, state.character);
        }
        let (_, pushes) = physics::step_with_pushes(w, &[state.platform]).unwrap();
        if pushes
            .iter()
            .any(|push| push.body.to_entity() == state.rider)
        {
            w.resource_mut::<PlayState>().carried = true;
        }
        if let Some(ray) = input.pointers().filter_map(|p| p.ray).last() {
            let convert = |[x, y, z]: [i32; 3]| Vec3::new(x as f32, y as f32, z as f32) / 65536.;
            let picked = physics::ray_first(
                w,
                convert(ray.origin),
                convert(ray.direction),
                10.,
                physics::QueryFilter::ALL,
            )
            .unwrap()
            .map(|hit| hit.body);
            w.resource_mut::<PlayState>().picked = picked;
        }
        if tick >= FIRST {
            let centre = w.require::<Transform>(state.platform).0.translation;
            let hits = physics::query(
                w,
                physics::Query::OverlapRegion {
                    min: centre + Vec3::new(-1., 0.25, -0.5),
                    max: centre + Vec3::new(1., 1., 0.5),
                },
                physics::QueryFilter::ALL,
                8,
            )
            .unwrap();
            w.resource_mut::<PlayState>().occupants =
                std::array::from_fn(|i| hits.get(i).map(|hit| hit.body));
        }
    }
}

fn start(args: Args) -> Sim {
    let mut sim = Sim::new::<Play>(args, 1, Identity::default()).unwrap();
    sim.hold_confirmation();
    sim
}

fn advance(sim: &mut Sim, end: u64) {
    while sim.tick().0 < end {
        let at = sim.tick();
        let kind = match at.0 {
            PUSH => Some(InputKind::Pressed("push".into())),
            PICK => Some(InputKind::Pointer(Pointer {
                position: [64, 64],
                view_size: [256, 256],
                view: 0,
                phase: PointerPhase::Down,
                ray: Some(Ray {
                    origin: [32768, 5 * 65536, 0],
                    direction: [0, -65536, 0],
                }),
            })),
            _ => None,
        };
        if let Some(kind) = kind {
            sim.input(InputEvent {
                at,
                player: Player(0),
                kind,
            })
            .unwrap();
        }
        sim.step(1);
    }
}

fn play_result(sim: &mut Sim) -> (PlayState, Vec3, Vec3, Vec3) {
    sim.edit(|w| {
        let state = *w.resource::<PlayState>();
        let translation = |entity| w.require::<Transform>(entity).0.translation;
        (
            state,
            translation(state.rider),
            translation(state.falling),
            translation(state.character),
        )
    })
}

fn motion_witness(rider: Vec3, falling: Vec3, character: Vec3) -> Result<(), &'static str> {
    if !(0.16..0.33).contains(&falling.y) {
        return Err("falling body does not settle in the container");
    }
    if rider.x < PLATFORM_START + 0.2 || !(1.18..1.32).contains(&rider.y) {
        return Err("moving platform does not carry its rider");
    }
    if character.x < 3.10 {
        return Err("input does not push the character");
    }
    Ok(())
}

pub fn digest() -> u64 {
    let mut live = start(Args::default());
    let mut hash = exact_game_data::Hasher::default();
    for end in 1..=FIRST {
        advance(&mut live, end);
        hash.u64(live.hash());
    }

    let checkpoint = live.checkpoint();
    let mut fork = live
        .fork(ForkBudget {
            ticks: END,
            bytes: 1 << 20,
        })
        .unwrap();
    let save = live.save();
    let mut load = Sim::load::<Play>(&save).unwrap();
    assert_eq!(load.save(), save);
    let mut observations = Vec::new();
    for end in FIRST + 1..=END {
        for sim in [&mut live, &mut fork, &mut load] {
            advance(sim, end);
        }
        let save = live.save();
        assert_eq!(fork.save(), save, "fork at tick {end}");
        assert_eq!(load.save(), save, "load at tick {end}");
        hash.u64(live.hash());
        observations.push(save);
    }
    let (state, rider, falling, character) = play_result(&mut live);
    motion_witness(rider, falling, character).unwrap();
    assert!(state.carried, "prescribed motion must report the rider");

    live.restore(&checkpoint).unwrap();
    assert_eq!(live.tick(), Tick(FIRST));
    for (i, save) in observations.into_iter().enumerate() {
        let end = FIRST + 1 + i as u64;
        advance(&mut live, end);
        assert_eq!(live.save(), save, "restore at tick {end}");
    }

    assert_eq!(
        state.picked,
        Some(EntityKey::from_entity(state.falling)),
        "pointer must pick the fallen ball"
    );
    assert!(
        state
            .occupants
            .contains(&Some(EntityKey::from_entity(state.rider))),
        "the rider must occupy the region above the platform"
    );
    hash.finish()
}

#[test]
fn play_continues_through_the_games_session() {
    println!("play digest {:#018x}", digest());
}

#[test]
fn seeded_omitting_the_push_is_refused_by_the_motion_witness() {
    let mut sim = start(Args { drop_push: true });
    advance(&mut sim, END);
    let (_, rider, falling, character) = play_result(&mut sim);
    assert_eq!(
        motion_witness(rider, falling, character),
        Err("input does not push the character")
    );
}
