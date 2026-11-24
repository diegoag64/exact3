//! Entities made from rows in bytes (LLP 1183.004 K22): a row is staged only in
//! a saved column the game writes, refused by its id otherwise, and the world is
//! not written until the commit; the entities are then the batch's handles,
//! each row in its column.

use exact_game_core::data::encode;
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;

struct G;
impl Game for G {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Transform(Pose::IDENTITY));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn at(x: f32) -> Transform {
    Transform(Pose {
        translation: Vec3::new(x, 0.0, 0.0),
        ..Pose::IDENTITY
    })
}

#[test]
fn rows_are_staged_apart_and_refused_by_column_with_nothing_written() {
    let mut sim = Sim::new::<G>((), 1, Identity::default()).unwrap();
    let hash = sim.hash();
    let links = list().columns.iter().find(|c| c.writer == By::Engine);
    let links = links.expect("the hierarchy's links").id;
    sim.edit(|w| {
        let mut staging = w.staging(2).unwrap();
        let row = encode(&at(3.0));
        let refused = [
            (links, Unstaged::Column(links)),
            (WorldPose::ID, Unstaged::Column(WorldPose::ID)),
            (7, Unstaged::Column(7)),
        ];
        for (id, why) in refused {
            assert_eq!(staging.stage(id, 0, &row), Err(why));
        }
        assert_eq!(staging.world().len(), 1);
    });
    assert_eq!(sim.hash(), hash, "a refused stage writes nothing");
    sim.edit(|w| {
        let mut staging = w.staging(2).unwrap();
        let next = [staging.entity(0), staging.entity(1)];
        for (k, x) in [3.0, 4.0].into_iter().enumerate() {
            staging
                .stage(Transform::ID, k as u32, &encode(&at(x)))
                .unwrap();
        }
        assert_eq!(staging.commit(), next);
        assert_eq!(*w.require::<Transform>(next[0]), at(3.0));
        assert_eq!(*w.require::<Transform>(next[1]), at(4.0));
    });
    let mut hand = Sim::new::<G>((), 1, Identity::default()).unwrap();
    hand.edit(|w| {
        w.spawn(at(3.0));
        w.spawn(at(4.0));
    });
    sim.step(1);
    hand.step(1);
    assert_eq!(
        sim.hash(),
        hand.hash(),
        "staged rows are the rows Rust spawns"
    );
}

/// A row whose bytes hold more than its value is refused and not kept: the
/// commit that follows spawns its entity with no such row.
#[test]
fn a_row_with_bytes_past_its_value_is_refused_and_not_staged() {
    let mut sim = Sim::new::<G>((), 1, Identity::default()).unwrap();
    sim.edit(|w| {
        let mut staging = w.staging(1).unwrap();
        let long = [&encode(&at(3.0))[..], &[0]].concat();
        let trailing = staging.stage(Transform::ID, 0, &long);
        assert!(matches!(trailing, Err(Unstaged::Row(_))), "{trailing:?}");
        let e = staging.commit()[0];
        assert!(w.alive(e));
        assert!(w.get::<Transform>(e).is_none(), "a refused row was kept");
    });
}

/// The batch is the handles the world gives next, every one spawned by the
/// commit whichever rows were staged; a staging dropped writes nothing.
#[test]
fn a_commit_spawns_the_whole_batch_and_a_dropped_staging_nothing() {
    let mut sim = Sim::new::<G>((), 1, Identity::default()).unwrap();
    let (hash, save) = (sim.hash(), sim.save());
    sim.edit(|w| {
        let mut staging = w.staging(3).unwrap();
        staging.stage(Transform::ID, 2, &encode(&at(5.0))).unwrap();
        drop(staging);
        assert_eq!(w.len(), 1);
    });
    assert_eq!((sim.hash(), sim.save()), (hash, save));
    sim.edit(|w| {
        let e = w.spawn(());
        w.despawn(e);
        let mut staging = w.staging(2).unwrap();
        assert_eq!(staging.entity(0).index, e.index);
        assert_ne!(staging.entity(0), e, "the handle the index takes now");
        staging.stage(Transform::ID, 1, &encode(&at(5.0))).unwrap();
        let made = staging.commit();
        assert_eq!(w.len(), 3);
        assert!(w.get::<Transform>(made[0]).is_none());
        assert_eq!(*w.require::<Transform>(made[1]), at(5.0));
    });
}

#[test]
#[should_panic(expected = "past the batch")]
fn a_row_past_the_batch_is_refused() {
    let mut sim = Sim::new::<G>((), 1, Identity::default()).unwrap();
    sim.edit(|w| {
        let mut staging = w.staging(2).unwrap();
        let _ = staging.stage(Transform::ID, 2, &encode(&at(5.0)));
    });
}
