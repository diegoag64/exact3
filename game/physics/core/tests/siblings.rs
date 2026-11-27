//! The two other consumers of marks in the game workspace, edited between ticks,
//! saved, loaded and stepped: each continues as the world that kept running.
//! Their answers are functions of saved state (the spatial index is rebuilt
//! whole after a load; triggers compare the current overlaps with the saved
//! pairs), so a mark lost by a load owes them nothing.

use exact_game_collide::{self as collide, Collider, Phase, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, touching, Limits};
use exact_game_spatial::{self as spatial, Extent, Filter, Grid};

mod heard {
    use exact_game_core::Data;

    /// What the last tick's question answered.
    #[derive(Clone, Debug, Default, PartialEq, Data)]
    pub struct Heard {
        #[data(owned)]
        pub list: Vec<u32>,
    }

    exact_game_core::components! { resources: [Heard] }
}
use heard::Heard;

struct Cells;
impl Grid for Cells {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 64;
}

struct Few;
impl Limits for Few {
    const PAIRS: usize = 16;
    const BODIES: bool = true;
}

fn at(x: f32) -> Transform {
    Transform(Pose {
        translation: Vec3::new(x, 0.0, 0.0),
        ..Pose::IDENTITY
    })
}

fn entity(index: u32) -> Entity {
    Entity {
        index,
        generation: 0,
    }
}

/// Asks the spatial index each tick which entities are within 2 of the origin.
struct Asking;
impl Game for Asking {
    type Args = ();
    fn registration() -> Registration {
        spatial::register::<Cells>(Registration::new()).list(heard::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Heard::default());
        for x in [0.0, 1.0, 6.0] {
            w.spawn((
                at(x),
                Extent {
                    half: Vec3::splat(0.5),
                },
            ));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let near = spatial::of(w).within(Vec3::ZERO, 2.0, Filter::ALL);
        let list = near.iter().map(|e| e.index).collect();
        *w.resource_mut::<Heard>() = Heard { list };
    }
}

/// Updates triggers each tick: one sensor at the origin, one ball beside it.
struct Doors;
impl Game for Doors {
    type Args = ();
    fn registration() -> Registration {
        let r = collide::register::<Cells>(Registration::new());
        kinematic::register::<Few>(r).list(heard::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Heard::default());
        touching::begin(w);
        let door = Shape::Box {
            half: Vec3::splat(1.0),
        };
        w.spawn((at(0.0), Collider::sensor(door)));
        let ball = Collider::new(Shape::Sphere { radius: 0.5 });
        w.spawn((at(1.0), ball));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let contacts = touching::update(w);
        let list = contacts
            .iter()
            .map(|c| c.high.index * 2 + u32::from(c.phase == Phase::Began))
            .collect();
        *w.resource_mut::<Heard>() = Heard { list };
    }
}

/// Edits between ticks, saves, loads, and steps both worlds `ticks` times,
/// comparing the hash and the answer after each.
fn continues<G: Game<Args = ()>>(edit: fn(&mut World), ticks: u32) -> Vec<Vec<u32>> {
    let mut live = Sim::new::<G>((), 1, Identity::default()).unwrap();
    live.step(3);
    live.edit(edit);
    let mut loaded = Sim::load::<G>(&live.save()).unwrap();
    let mut answers = Vec::new();
    for tick in 0..ticks {
        live.step(1);
        loaded.step(1);
        assert_eq!(live.hash(), loaded.hash(), "hash after {tick} ticks");
        let heard = live.world().resource::<Heard>().list.clone();
        assert_eq!(heard, loaded.world().resource::<Heard>().list, "answer");
        answers.push(heard);
    }
    answers
}

#[test]
fn spatial_index_continues_after_an_edit_save_and_load() {
    // Move the far entity next to the origin, and the near one away.
    let answers = continues::<Asking>(
        |w| {
            w.require_mut::<Transform>(entity(2)).0 = at(0.5).0;
            w.require_mut::<Transform>(entity(1)).0 = at(9.0).0;
        },
        3,
    );
    assert_eq!(answers[0], [0, 2], "the edit is seen on both paths");
}

#[test]
fn triggers_continue_after_an_edit_save_and_load() {
    // The ball leaves the sensor between ticks: its pair ends once on both paths.
    let answers = continues::<Doors>(|w| w.require_mut::<Transform>(entity(1)).0 = at(9.0).0, 3);
    assert_eq!(answers[0], [2], "the pair ends on the first tick");
    assert!(answers[1..].iter().all(Vec::is_empty));
    // A filter edit: the ball is on no layer and touches none.
    let answers = continues::<Doors>(
        |w| {
            let mut ball = w.require_mut::<Collider>(entity(1));
            (ball.on, ball.touches) = (0, 0);
        },
        2,
    );
    assert_eq!(answers[0], [2], "the filtered pair ends on the first tick");
}
