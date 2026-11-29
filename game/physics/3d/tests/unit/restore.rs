//! Restore refresh work is counted where the physics index reads a row, and
//! joint work where a refresh installs or removes a joint.
use crate::fallback_tests::common;
use crate::*;
use common::{body, scene};
use std::time::Instant;

/// `n` sleepers, every other pair joined; returns the first body and joint.
fn sleepers(n: usize) -> (exact_game_core::Sim, Entity, Entity) {
    let mut sim = scene();
    sim.hold_confirmation();
    let (first, joint) = sim.edit(|w| {
        let mut first = None;
        let mut bodies = Vec::new();
        for i in 0..n {
            let e = body(
                w,
                i as f32 * 3.,
                0.,
                MotionKind::DYNAMIC,
                common::circle(0.25),
            );
            set(
                w,
                e,
                Velocity3D {
                    flags: FLAG_ASLEEP,
                    quiet_ticks: 30,
                    ..Default::default()
                },
            );
            first.get_or_insert(e);
            bodies.push(e);
        }
        let mut joint = None;
        for pair in bodies.chunks(2).step_by(2) {
            let j = w.spawn(());
            set(
                w,
                j,
                Joint3D {
                    endpoints: [pair[0], pair[1]].map(EntityKey::from_entity),
                    rest_length: 3.,
                    hertz: 2.,
                    damping_ratio: 0.5,
                    ..Default::default()
                },
            );
            joint.get_or_insert(j);
        }
        (first.unwrap(), joint.unwrap())
    });
    sim.step(1);
    (sim, first, joint)
}

fn restore_work(seed: bool, joint_seed: bool) -> Result<(), &'static str> {
    let mut unchanged = true;
    for n in [1_000, 8_000] {
        let (mut sim, changed, joint) = sleepers(n);
        let checkpoint = sim.checkpoint();
        let mut samples = Vec::new();
        let mut seen = 0;
        for _ in 0..32 {
            sim.edit(|w| {
                let cap = w.capability_mut::<Physics3D>();
                cap.state.0.refresh_rows = 0;
                if seed {
                    cap.invalidate();
                }
            });
            sim.restore(&checkpoint).unwrap();
            let start = Instant::now();
            sim.step(1);
            samples.push(start.elapsed());
            seen = seen.max(sim.edit(|w| w.capability::<Physics3D>().state.0.refresh_rows));
        }
        samples.sort_unstable();
        let p95 = samples[(samples.len() * 95).div_ceil(100) - 1];
        println!("restore quiet sleepers={n} rereads={seen} next tick p95={p95:?}");
        unchanged &= seen == 0;
        if seen != 0 {
            continue;
        }
        if n == 8_000 && !cfg!(debug_assertions) {
            assert!(p95.as_micros() < 50, "first tick p95 {p95:?}");
        }

        sim.edit(|w| {
            let mut pose = w.require::<Transform>(changed).0;
            pose.translation.x = -4.;
            w.insert(changed, Transform(pose));
        });
        sim.step(1);
        sim.edit(|w| w.capability_mut::<Physics3D>().state.0.refresh_rows = 0);
        let start = Instant::now();
        sim.restore(&checkpoint).unwrap();
        sim.step(1);
        let elapsed = start.elapsed();
        let visited = sim.edit(|w| w.capability::<Physics3D>().state.0.refresh_rows);
        println!(
            "restore one changed page sleepers={n} rereads={visited} restore and tick={elapsed:?}"
        );
        assert!(
            (1..=512).contains(&visited),
            "one changed page reread {visited} rows"
        );
        sim.edit(|w| {
            assert_eq!(w.capability::<Physics3D>().last.report.active_bodies, 0);
            assert!(crate::step::rebuilt_equals_in(w));
        });

        // One changed joint: a restore repairs that joint's page alone.
        sim.edit(|w| {
            let mut j = *w.require::<Joint3D>(joint);
            j.rest_length = 2.5;
            set(w, joint, j);
        });
        sim.step(1);
        sim.edit(|w| {
            let d = &mut w.capability_mut::<Physics3D>().state.0;
            d.joint_reads = 0;
            d.joint_seed = joint_seed;
        });
        sim.restore(&checkpoint).unwrap();
        sim.step(1);
        let joints = sim.edit(|w| w.capability::<Physics3D>().state.0.joint_reads);
        println!(
            "restore one changed joint sleepers={n} joints={} joint reads={joints}",
            n / 4
        );
        // A restore yields every row of a replaced page: at most 512 joints,
        // each removed and installed, whatever the world holds.
        if !(1..=1024).contains(&joints) {
            return Err("one changed joint read more than its page");
        }
        assert!(rebuilt_equals(&mut sim));
    }
    unchanged
        .then_some(())
        .ok_or("an unchanged restore reread collider rows")
}

#[test]
#[ignore = "restore law runs hourly"]
fn restore_repairs_only_marked_rows() {
    restore_work(false, false).unwrap();
}

#[test]
#[ignore = "restore law runs hourly"]
fn seeded_restore_rebuild_is_refused() {
    assert_eq!(
        restore_work(true, false),
        Err("an unchanged restore reread collider rows")
    );
}

#[test]
#[ignore = "restore law runs hourly"]
fn seeded_full_joint_reinstall_is_refused() {
    assert_eq!(
        restore_work(false, true),
        Err("one changed joint read more than its page")
    );
}

/// Seed: a mark repair that drops one marked proxy leaves an index that
/// differs from a rebuild; the unseeded repair of the same restore does not.
#[test]
#[ignore = "restore law runs hourly"]
fn seeded_dropped_mark_differs_from_a_rebuild() {
    for seed in [false, true] {
        let (mut sim, changed, _) = sleepers(1_000);
        let checkpoint = sim.checkpoint();
        sim.edit(|w| {
            let mut pose = w.require::<Transform>(changed).0;
            pose.translation.x = -4.;
            w.insert(changed, Transform(pose));
        });
        sim.step(1);
        sim.edit(|w| w.capability_mut::<Physics3D>().state.0.drop_seed = u8::from(seed));
        sim.restore(&checkpoint).unwrap();
        let equal = rebuilt_equals(&mut sim);
        assert_eq!(
            equal, !seed,
            "seeded {seed}: index equals a rebuild {equal}"
        );
    }
}
