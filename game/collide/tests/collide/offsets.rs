//! A collider owns its entity's box whole: an entity given an extent and a
//! spatial offset off its origin, then a collider, loses the offset, so the
//! index bounds the collider where collide places it; an offset written beside
//! the collider is taken off again; and the collider removed takes its extent
//! and layers with it.

#[cfg(debug_assertions)]
use super::refused;
use super::{Check, Meter};
use exact_game_collide::{self as collide, Collider, Filter, Probe, Ray, Seed, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_spatial::{self as spatial, Extent, Grid, Layers, Offset};

/// A grid of two-unit cells that registers offsets.
pub struct TwoOffsets;
impl Grid for TwoOffsets {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 64;
    const OFFSETS: bool = true;
}

/// One entity at the origin with an extent about `(100, 0, 0)`.
pub struct Moved;

impl Game for Moved {
    type Args = ();
    fn registration() -> Registration {
        let r = collide::register::<TwoOffsets>(Registration::new());
        r.capability(None, |key| Box::new(Meter(key)))
    }
    fn setup(w: &mut World, _: &()) {
        let half = Vec3::ONE;
        let off = Offset(Vec3::new(100.0, 0.0, 0.0));
        w.spawn((Transform(Pose::IDENTITY), Extent { half }, off));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// What a ray through the origin, an overlap at it and the index near it find.
fn found(w: &mut World) -> (Option<Entity>, Vec<Entity>, Vec<Entity>) {
    let ray = Ray {
        origin: Vec3::new(-2.0, 0.0, 0.0),
        direction: Vec3::X,
        max: 4.0,
        filter: Filter::EVERY,
    };
    let probe = Probe {
        shape: Shape::Sphere { radius: 0.5 },
        pose: Pose::IDENTITY,
        filter: Filter::EVERY,
    };
    let view = collide::of(w);
    let hit = view.raycast(&ray).map(|h| h.entity);
    let over = view.overlap(&probe).iter().map(|o| o.entity).collect();
    let near = spatial::of(w).within(Vec3::ZERO, 0.5, spatial::Filter::ALL);
    (hit, over, near)
}

fn adopted(seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Moved>((), 1, Identity::default()).map_err(|e| format!("{e:?}"))?;
    #[cfg(debug_assertions)]
    sim.edit(|w| seeds.iter().for_each(|s| collide::inject(w, *s)));
    #[cfg(not(debug_assertions))]
    let _ = seeds;
    sim.step(1);
    sim.edit(|w| {
        let e = w
            .query::<&Extent>()
            .iter()
            .map(|r| r.0)
            .next()
            .expect("one");
        let ball = Collider::new(Shape::Sphere { radius: 1.0 });
        w.insert(e, ball);
        let at = found(w);
        let offset = w.get::<Offset>(e).map(|o| *o);
        ensure!(
            at == (Some(e), vec![e], vec![e]) && offset.is_none(),
            "given a collider, the entity keeps the offset {offset:?}; a ray, an overlap and \
             the index at the origin find {at:?}"
        );
        w.insert(e, Offset(Vec3::new(100.0, 0.0, 0.0)));
        let again = found(w);
        let offset = w.get::<Offset>(e).map(|o| *o);
        ensure!(
            again == at && offset.is_none(),
            "an offset written beside the collider stays as {offset:?}, and finds {again:?}"
        );
        collide::remove(w, e);
        let gone = found(w);
        let rows = (w.has::<Extent>(e), w.has::<Layers>(e), w.has::<Offset>(e));
        ensure!(
            gone == (None, vec![], vec![]) && rows == (false, false, false),
            "the collider removed, the entity has extent, layers and offset {rows:?}, and a ray, \
             an overlap and the index find {gone:?}"
        );
        ensure!(
            spatial::Spatial::rebuilt_equals(w),
            "the index differs from a rebuild"
        );
        Ok(())
    })
}

#[test]
fn a_collider_owns_its_entitys_box_whole() {
    adopted(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_offset_kept_beside_a_collider_is_refused() {
    refused(adopted(&[Seed::OffsetKept]), "keeps the offset");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_offset_written_after_and_unread_is_refused() {
    refused(
        adopted(&[Seed::OffsetUnread]),
        "an offset written beside the collider",
    );
}
