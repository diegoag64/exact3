use super::*;
use crate::*;

#[path = "../retention_cases/mod.rs"]
mod retention_cases;

fn pose(t: u64) -> Pose {
    Pose {
        translation: exact_game_core::math::Vec3::new(t as f32, 0.0, 0.0),
        ..Pose::IDENTITY
    }
}
fn window_check(single_window: bool) {
    let mut ring = Ring::new(6);
    if single_window {
        ring.entries.resize(8, None);
    }
    for t in 0..=20 {
        ring.sample(Tick(t), Tick(t.saturating_sub(1)), pose(t), 65536, false);
    }
    assert_eq!(ring.restore(Some(Tick(12))), Restored::Retained);
    for t in 7..=12 {
        assert_eq!(
            ring.birth(Tick(t), 0, pose(12), 0),
            (pose(t), 65536),
            "live birth window"
        );
    }
}
#[test]
fn seeded_single_window_is_refused_by_restored_births() {
    window_check(false);
    assert!(std::panic::catch_unwind(|| window_check(true)).is_err());
}
fn fill_check(keep_abandoned: bool) {
    let mut ring = Ring::new(8);
    ring.sample(Tick(1), Tick(0), pose(1), 65536, false);
    ring.sample(Tick(6), Tick(1), pose(6), 32768, false);
    let fill = *ring.entry(Tick(3)).unwrap();
    ring.restore(Some(Tick(4)));
    if keep_abandoned {
        ring.write(fill);
    }
    assert!(
        ring.entry(Tick(3)).is_none(),
        "abandoned fill must be removed by restore"
    );
    assert_eq!(ring.latest(Tick(4)).unwrap().0.tick, Tick(1));
}
#[test]
fn seeded_abandoned_fill_is_refused_by_the_ring_restore() {
    fill_check(false);
    assert!(std::panic::catch_unwind(|| fill_check(true)).is_err());
}

#[test]
#[should_panic(expected = "gap births at 5")]
fn seeded_restored_gap_mistaken_for_a_sample_is_refused() {
    let (boundary, targets) = retention_cases::GAPS[0];
    retention_cases::gap(boundary, targets, true, |ring| {
        ring.samples[4] = Some(Tick(4))
    });
}

#[test]
#[should_panic(expected = "ring base expires")]
fn seeded_particle_base_kept_forever_is_refused() {
    let mut base = None;
    retention_cases::expiry(|ring, _| {
        base = base.or(ring.base);
        ring.base = base;
    });
}

#[test]
#[should_panic(expected = "trail base expires")]
fn seeded_trail_base_kept_forever_is_refused() {
    let mut base = None;
    retention_cases::expiry(|_, trail| {
        base = base.or(trail.base);
        trail.base = base;
    });
}

fn marker_work(mut perturb: impl FnMut(&mut Ring)) {
    // Each call scans at most seven capacity-sized lists plus three anchor slots.
    // It changes one CPU marker and materializes no more than capacity records.
    for (count, life) in [(2, 2), (16, 58)] {
        let mut totals = [0, 0, 0];
        for _ in 0..count {
            let mut ring = Ring::with_depth(life, 2);
            ring.sample(Tick(1), Tick(0), pose(1), 65536, false);
            let payload = ring.payload();
            for t in 2..=2 * ring.capacity() as u64 + 1 {
                ring.reset_work();
                ring.sample(Tick(t), Tick(t - 1), pose(1), 65536, false);
                perturb(&mut ring);
                assert!(
                    ring.visits() <= 7 * ring.capacity() as u64 + 3,
                    "sample scan bound"
                );
                assert!(
                    (1..=2).contains(&ring.markers()),
                    "one marker and at most one retained predecessor"
                );
                assert_eq!(ring.writes(), 0, "unchanged payload writes");
                let current: Vec<_> = ring.payload().into_iter().flatten().collect();
                let original: Vec<_> = payload.iter().flatten().copied().collect();
                assert_eq!(
                    &current[64..],
                    &original[64..],
                    "unchanged serialized slot bytes"
                );
                let expected_base = if ring.base().is_some() {
                    &original[..64]
                } else {
                    &[0; 64]
                };
                assert_eq!(
                    &current[..64],
                    expected_base,
                    "only base expiry changes bytes"
                );
                totals[0] += ring.visits();
                totals[1] += ring.markers();
            }
            ring.reset_work();
            ring.sample(Tick(1000), Tick(16), pose(1000), 0, false);
            assert!(
                ring.visits() <= 7 * ring.capacity() as u64 + 3,
                "sample scan bound"
            );
            assert!(
                ring.writes() <= ring.capacity() as u64,
                "materialized entry bound"
            );
            totals[2] += ring.writes();
        }
        eprintln!("marker cost rings={count} life={life} resting_visits={} markers={} payload_writes=0 changed_entries={}", totals[0], totals[1], totals[2]);
    }
}
#[test]
fn unchanged_samples_cost_one_marker_and_no_payload_bytes() {
    marker_work(|_| {});
}
#[test]
#[should_panic(expected = "sample scan bound")]
fn seeded_excess_sample_scan_is_refused() {
    marker_work(|ring| ring.visits += 8 * ring.capacity() as u64);
}
#[test]
#[should_panic(expected = "unchanged payload writes")]
fn seeded_marker_materialization_at_rest_is_refused() {
    marker_work(|ring| {
        let entry = ring.latest(Tick(u64::MAX)).unwrap().0;
        ring.write(entry);
    });
}

#[path = "../phase_cases/mod.rs"]
mod phase_cases;
#[test]
#[should_panic(expected = "assertion `left == right` failed")]
fn seeded_base_expiring_before_fractional_birth_dies_is_refused() {
    phase_cases::fractional_base(|ring| ring.base = None);
}
#[test]
#[should_panic(expected = "assertion `left == right` failed")]
fn seeded_unchanged_restore_using_a_fill_as_boundary_is_refused() {
    phase_cases::unchanged_restore(|ring| ring.samples[4] = Some(Tick(4)));
}
