use exact_game_core::{
    math::{Pose, Vec3},
    Entity, Owner,
};
use exact_game_fx::*;
fn pose(x: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, 0.0, 0.0),
        ..Pose::IDENTITY
    }
}

#[test]
fn law3_samples_fills_wrap_and_restores() {
    let mut ring = Ring::new(6);
    ring.sample(Tick(1), Tick(0), pose(1.0), 65536, false);
    ring.sample(Tick(2), Tick(1), pose(1.0), 65536, false);
    ring.sample(Tick(6), Tick(2), pose(6.0), 16384, false);
    assert_eq!(ring.entry(Tick(2)).unwrap().pose, pose(1.0));
    for tick in 3..6 {
        let entry = ring.entry(Tick(tick)).unwrap();
        assert_eq!(entry.pose, pose(1.0 + (tick - 2) as f32 * 1.25));
        assert_eq!(entry.density, 16384);
    }
    let first = ring.entry(Tick(1)).unwrap().payload();
    ring.restore(Some(Tick(4)));
    assert_eq!(ring.entry(Tick(1)).unwrap().payload(), first);
    assert!(ring.entry(Tick(2)).unwrap().sample);
    for tick in 3..=6 {
        assert!(ring.entry(Tick(tick)).is_none());
    }
    ring.sample(Tick(100), Tick(99), pose(100.0), 65536, true);
    assert!(ring.entry(Tick(1)).is_none());
    assert_eq!(ring.entry(Tick(99)).unwrap().pose, pose(100.0));
    ring.restore(None);
    assert!(ring.entry(Tick(100)).is_none());
}

#[cfg(debug_assertions)]
#[test]
fn law3_counted_work_is_zero_at_rest_and_bounded_by_capacity() {
    for count in [2, 64] {
        let mut rings = vec![Ring::new(60); count];
        for ring in &mut rings {
            ring.sample(Tick(1), Tick(0), pose(0.0), 65536, false);
            ring.reset_work();
            for tick in 2..100 {
                ring.sample(Tick(tick), Tick(tick - 1), pose(0.0), 65536, false);
            }
            assert_eq!(ring.writes(), 0);
            ring.sample(Tick(1000), Tick(99), pose(10.0), 32768, false);
            assert!(ring.writes() <= ring.capacity() as u64);
        }
        eprintln!(
            "rings={count} rest_writes=0 changed_writes={} capacity_each={}",
            rings.iter().map(Ring::writes).sum::<u64>(),
            rings[0].capacity()
        );
    }
}

fn owner(index: u32) -> Owner {
    Owner::Entity(Entity {
        index,
        generation: 1,
    })
}
#[test]
fn law9_admission_uses_owner_order_and_whole_generations() {
    for budget in [256, 4096] {
        let mut rows = vec![
            Candidate {
                owner: owner(2),
                part: 0,
                slots: budget,
                rings: 0,
            },
            Candidate {
                owner: owner(1),
                part: 0,
                slots: budget,
                rings: 0,
            },
        ];
        let admitted = admit(&mut rows, budget, 0);
        assert_eq!(admitted, vec![true, false]);
        assert_eq!(rows[1].owner, owner(2));
        rows.reverse();
        assert_eq!(admit(&mut rows, budget, 0), admitted);
    }
}

#[test]
fn law3_a_teleport_has_no_interpolated_join() {
    let mut ring = Ring::new(6);
    ring.sample(Tick(1), Tick(0), pose(0.0), 65536, false);
    ring.sample(Tick(2), Tick(1), pose(100.0), 65536, true);
    assert_eq!(ring.birth(Tick(1), 128, pose(100.0), 65536).0, pose(0.0));
}

#[test]
fn trail_points_follow_spacing_ticks_breaks_and_restore() {
    let mut trail = TrailPoints::new(TrailEffect::points(3).life(6).width(0.2, 0.0));
    assert!(trail.sample(Tick(1), pose(0.0), false));
    assert!(!trail.sample(Tick(1), pose(1.0), false));
    assert!(!trail.sample(Tick(2), pose(0.01), false));
    assert!(trail.sample(Tick(3), pose(1.0), false));
    assert!(trail.sample(Tick(4), pose(2.0), false));
    assert_eq!(trail.deadline(), Some(Tick(11)));
    trail.restore(Some(Tick(3)));
    assert_eq!(trail.points().count(), 2);
    assert!(trail.sample(Tick(4), pose(100.0), true));
    assert_eq!(trail.points().count(), 3);
    assert!(trail.points().next_back().unwrap().broke);
    trail.restore(Some(Tick(3)));
    assert_eq!(trail.points().count(), 2);
    trail.restore(None);
    assert_eq!(trail.points().count(), 0);
}
